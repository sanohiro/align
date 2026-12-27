# Test execution policy

The test suite has two distinct jobs:

1. prove on every change that the compiler still builds and its vertical path
   still works;
2. protect individual implementations with deep, expensive regression checks.

Those jobs must not share one mandatory command.

## Audit baseline

The 2026-08-05 audit found:

- 3,238 Rust test functions across the workspace;
- 167 `align_driver` integration-test binaries containing 2,395 tests and
  57,274 lines of test source;
- about 25 seconds of macOS startup per linked driver test binary on the
  audited machine even for `--list`, implying roughly 70 minutes before test
  work if all 167 binaries are launched;
- 10 differential tests that each compile and run 150–200 generated programs;
- two frontend fuzz loops with 12,000 seeds each and a formatter loop with
  10,000 seeds;
- 14 driver test binaries using real sockets and 32 using the filesystem;
- runtime tests that include TLS, timeouts, process control, fd-leak cycles,
  cryptographic cost cases and 10,000–100,000-iteration stress loops;
- measurement harnesses and wall-time assertions embedded in test targets.

Most of these tests have a valid regression role. Their accumulation into one
all-or-nothing `cargo test --workspace` result did not. The test-function count
grew from 936 on 2026-07-01 to 3,238 on 2026-08-05; growth at that rate requires
ownership and cost control rather than a larger universal gate.

## Ordinary PR gate

Run:

```text
scripts/test-pr.sh
```

This gate is deliberately fixed and bounded:

1. build the workspace, including the runtime archive;
2. run the explicit deterministic library-test list for the compiler crates and
   the small interface/formatter integration targets;
3. run `align_driver/tests/m0.rs`, which covers source checking, HIR-to-MIR
   lowering, native object emission, linking, execution, and a rejected
   program.

Those binaries are compiled in one `cargo test --no-run` build graph and then
executed concurrently, because a few single-threaded stress tests own nearly all
of the run time and separate `cargo test` invocations cannot overlap — cargo
holds the target-directory lock across the test run, not only the build. The
gate therefore runs every binary rather than stopping at the first failure. A
successful run emits phase and aggregate summaries only. On failure, it replays
the complete captured output of every failing binary with its name, exit code,
and duration. `ALIGN_TB_VERBOSE=1` restores per-binary start lines and
successful output for an investigation. `ALIGN_GATE_JOBS` overrides the process
count. The bounded compiler gate defaults to at most two binary processes,
capped by the host's CPU count; its caller supplies `--default-jobs 2` to the
shared runner. Callers without that option retain the CPU-count default.

By default, a run that remains active emits at most one bounded progress line
per minute: completed and launched counts plus the
at-most-`ALIGN_GATE_JOBS` active binary names. An interrupt replays captured
complete and partial logs before cleanup. Thus routine success stays small
while a job timeout still identifies its last active work.

Each binary runs with `RUST_TEST_THREADS` set to the CPU count divided by that
process count, rounded down and clamped to at least one. On a four-CPU host the
bounded gate therefore runs two processes with two test threads each; on one
CPU it stays one process with one thread. Splitting the CPU budget between both
levels lets a long compiler suite overlap independent tests after the short
binaries finish. Test selection, stress depths and failure reporting are unchanged.

Full PR and main CI run on Linux x86_64 and ARM64. ARM64 builds release
artifacts and runs the packaged-command smoke test. Nightly covers that smoke
test on x86_64. Ordinary macOS builds run locally. The versioned release
workflow still builds and verifies the Apple Silicon distribution.

Routine PR and nightly Cargo build, Clippy, and test phases use
`scripts/run-quiet.sh`: output is captured and a successful phase prints one
elapsed-time summary, while a failed phase replays its complete log and
preserves its exit status. Machine-readable Cargo stdout can be retained in an
artifact file without printing it. `ALIGN_QUIET_VERBOSE=1` restores successful
human output, and an interrupt replays the partial captured output before
cleanup. This is an output-volume policy only; it changes no selected test,
timeout, or verdict.

An inverted self-test uses `--expect-failure`: a non-zero child status becomes
one successful summary that includes the observed status, while an unexpected
zero replays the captured output and fails the wrapper. This keeps expected-red
configuration owners terse without weakening their verdict.

The planned `core.test` implementation follows the same output-volume boundary. Its focused owner
commands and any CI phase that invokes them run through `scripts/run-quiet.sh` or the existing
bounded-binary wrapper: success emits one phase/aggregate line, while failure or interruption
replays the complete captured owner log. `ALIGN_QUIET_VERBOSE=1` remains the explicit investigation
mode. This wrapper changes no test selection, timeout, concurrency, or verdict; the language
runner's own one-line successful suite and failure-only bounded child evidence remain independently
tested.

The ordinary gate does not run:

- the full driver regression corpus;
- differential fuzzers;
- real network, TLS, filesystem, timeout, process, or fd-leak suites;
- performance or scaling measurements;
- repeated concurrency and artifact-staging stress tests.

The compiler library list is intentionally explicit in `scripts/test-pr.sh`.
Adding a new workspace crate does not silently add its tests to every PR; the
new crate must first be given an intentional owner and gate classification.

## PR sequencing and review cost

The draft PR is a review-ready checkpoint, not the place to discover basic
correctness problems. Before opening a draft for a code change, finish the
coherent implementation, run the applicable self-review checklist, run a fresh
adversarial preflight on the local diff, and pass the focused owner target plus
the bounded PR gate. `scripts/pre-pr.sh` records those checks against the exact
HEAD, and `scripts/open-pr.sh` is the required agent path for opening the draft.
CI rejects a missing or stale attestation. This keeps obvious ownership,
malformed-input, ABI, and cross-stage omissions out of the external review cycle.

The preflight is the one required full-diff review. Do not assign another
reviewer the unchanged complete scope after opening the draft. Verify the
complete finding set and batch all valid fixes into one coherent follow-up.
`scripts/pre-pr.sh --findings-fixed` binds that reviewed candidate and the
later fix commit into one closure record after the focused owner check and
bounded gate pass. It does not claim that the final SHA received a CLEAN
verdict.

A second complete independent review is required only when the fix changes a
public contract or strategy, changes an IR shape, materially crosses three or
more compiler layers, or responds to a P1 by redesigning the implementation. A
small ownership, cleanup, FFI, or ABI correction receives a review of the
changed slice and root-cause class, not another reading of the unchanged full
diff. The normal completion cycle is review once, fix all findings once, run
the affected owner checks once, and finish.

`scripts/review-bounded.sh` has no default wall-clock cutoff. Its watchdog stops
only after the configured stall interval has no log growth and no process
CPU/state progress. An optional user-supplied maximum duration bounds one
invocation. At elapsed checkpoints, inspect the process group, log growth, and
last completed action before deciding whether to continue. Time alone is not a
verdict. If no verdict exists after a stall or explicit bound, preserve
completed findings and continue only from the unfinished scope; do not restart
the same broad review or manufacture `CLEAN` from elapsed time.

Do not rerun the same broad review or broad test gate on an unchanged tree.
After an ordinary review fix, run the smallest owner targets that can detect a
regression in the changed lines. Preserve earlier successful broad results when
only documentation or review records change, and let CI provide the final broad
gate. Review automation does not run tests. Ordinary implementation work must
not promote `cargo test --workspace` into the PR path.

An acceptance-ledger row does not imply a distinct new test or invocation.
One parameterized owner may close many rows, and existing coverage is sufficient
when it would fail for the changed regression. Exhaustive field-by-field or
Cartesian mutation is reserved for public wire/ABI contracts, ownership or
memory safety, and malformed input capable of panic or miscompilation. Internal
representation-preserving work adds only discriminating coverage.

The final SHA-bound status records the original review cycle plus its bounded
finding closure. A later push cannot inherit that result.

A non-normative documentation-only PR uses `scripts/pre-pr.sh --docs-only`.
It retains the SHA/base guard but requires no code review. The PR wrapper marks
the required review status as docs-only exempt.
Broad normative design changes still use their design review gate.

## Feature qualification versus change regression

Load, stress, fuzz, resource, protocol, and cross-platform matrices qualify a
feature when that feature is implemented or changed. Their green result remains
evidence for that feature; unrelated changes do not expire it.

Rerun such a suite only when the change touches its implementation owner, a
shared invariant it consumes (for example ABI, allocator, scheduler, or
runtime ownership), its external dependency/toolchain/platform, or the release
surface that promises it. A type-inference change does not rerun HTTP load or
fd-leak tests merely because all three live in the workspace. Conversely, an
allocator or scheduler change may legitimately select several feature suites
because the impact reaches them.

This is distinct from unit-test growth. Cheap deterministic units may
accumulate in the bounded gate. Expensive feature qualification is selected by
impact, not accumulated into a universal regression tax.

## Change-specific verification

The author must run the narrow regression targets that own the changed
behavior. Examples:

```text
scripts/cargo.sh test -p align_driver --test par_map
scripts/cargo.sh test -p align_driver --test fuzz_differential
scripts/cargo.sh test -p align_driver --test m11_http_server
scripts/cargo.sh test -p align_runtime --lib http_client
scripts/cargo.sh test -p align_runtime --lib par_map
```

`fuzz_differential` runs every deterministic oracle case, including the
`Result` `?`-propagation chain, in its ordinary owner target. The Result-chain
owner gives each generated executable a five-second deadline and has a direct
nonterminating-child regression for kill/reap cleanup.

A correctness-only change that does not alter a performance path uses its owner
target and the bounded code gate. Network, filesystem, timeout, process, and fd
work runs the corresponding real-resource target in an unrestricted
environment. A test should be added to an existing owner target when possible;
do not create another cross-cutting integration matrix for a unit-level rule.

Foreground watch builds are owned by `align_watch`'s library tests,
`align_driver`'s `watch_link` library tests, and the real-binary
`crates/align_driver/tests/watch_build.rs` target. Together they cover input/evidence ordering,
alias repair and collation cleanup, semantic/topology rearming, ordinary and ThinLTO revisions,
import disappearance/recovery, native registration generations, child framing and cleanup,
last-good publication, CLI exclusion, and graceful stop. Run those focused owners before the
bounded code gate when watch observation, publication, native events, or captured tool execution
changes.

Function-partition ThinLTO is owned by
`crates/align_driver/tests/function_thin_lto.rs` plus the existing
`thin_lto.rs`, `thin_lto_cache.rs`, `thin_lto_sv.rs`, and watch owners. Run
`bench/function_incremental/run.sh` locally only when partition formation,
fingerprinting, phase caching, or completion changes the item-6 performance or
resource path; it is not part of the bounded correctness gate.

Request 14's exclusive filesystem publication implementation keeps its owner
evidence in the existing filesystem boundary. `crates/align_driver/tests/m9_fs.rs`
owns source formation, imports, execution, writer ownership, control flow, and
readback. `align_runtime` owners cover malformed ABI views, exclusive-open and
no-replace native flags, errno mapping, partial writes, Drop, fd cleanup, and
accepted-platform controls. The runtime ABI declaration golden owns the exact
planned symbols and shapes. The sibling `c6f2-request14-adoption` target owns
the two-final absence rechecks, result-then-evidence race, interruption,
cleanup-status precedence, controlled ext4/tmpfs or APFS environment, and
forbidden-workaround checks. No benchmark is required. A Rust implementation
still uses `align-self-review`, the focused owner target, the bounded gate, and
Clippy before the normal review/preflight/PR flow.

### Service-dependent required suites run locally first

The required `PostgreSQL integration` CI job gates its suites on
`ALIGN_DB_POSTGRES_REQUIRED=1`, so without a configured database they skip
locally and their first execution silently moves to CI. That made CI the
discovery loop: recent `pkg.db` waves paid repeated push→wait→read-log
round-trips for failures that reproduce locally in seconds.

The required check remains present on every PR, but the provisioned service job
runs only when the exact committed diff reaches the database boundary. Direct
`apps/db`, `pkg_db_*`, DB harness/fixture/golden, dependency, DB toolchain, and
CI-gate changes qualify. Shared test harnesses and binary-runner machinery
consumed by the DB suites also qualify. Dedicated `db_*` and static
artifact/input/runtime/query-metadata production modules qualify by path. A
changed or deleted mixed compiler source or owner-test file qualifies when a
zero-context changed hunk or its function header names the `pkg.db`,
PostgreSQL/libpq, or SQLite boundary. Deleted direct DB paths qualify by path;
unrelated deletions do not. Uncomputable diffs fail closed. Other documentation,
tooling, applications, leaf tests, and mixed-source changes do not spend the
roughly fifteen-minute service gate. `scripts/db-ci-scope.sh` owns that classification and
`scripts/test-db-ci-scope.sh` pins its positive, negative, and fail-closed
cases.

Pull requests run the classifier from the current trusted base tip, never from
the proposed checkout; changing the classifier itself therefore requires the
service job under the preceding trusted rules. Its introduction has one
fail-closed bootstrap: while the base has no classifier, the service always
runs. Direct pushes likewise use the preceding main revision's classifier.

The lightweight `PostgreSQL integration (required)` result always runs and
fails if classification failed or if a required service job did not succeed;
job-level skipping therefore cannot conceal a classifier failure. A main push
skips the service only when GitHub's commit-to-pull-request API identifies the
exact head as a merged PR into that branch. That PR already passed the same
required check against GitHub's test merge. An unassociated direct push still
classifies its exact diff, and manual dispatch always provisions both database
services.

`scripts/db-verify-local.sh` is the CI-parity local gate: it starts a
disposable Docker `postgres:16.4` with no optional extension and an isolated
`pgvector/pgvector:0.8.6-pg16-bookworm` service with CI's exact credentials and environment,
runs the same inverted required-mode self-tests, and tears both containers down.
Both it and CI delegate the fourteen `pkg.db` owner suites to
`scripts/run-db-suites.sh`. The local gate builds `q1`, `q2`, `q3`, `q4a`,
`q4b`, `q5a`, `q5b1`, `q5b2`, `q6`, `a1`, `pool`, `a2`, `callbacks`, and
`vc1` in one Cargo graph. CI partitions that exact set into four measured
shards, each with disposable PostgreSQL and pgvector services; the required
result aggregates all four. Every invocation checks its produced binary set in
both directions and runs the binaries through the bounded gate's shared runner.
`ALIGN_GATE_JOBS` sets the process count and divides libtest threads across it;
each four-core CI shard uses two processes with two libtest threads rather than
serializing the large owners inside one single-threaded process. Every shard
carries the repository's hard 30-minute test budget; crossing it is a
performance failure, not a reason to extend the timeout. The VC1 setup explicitly
creates `vector`, verifies extension version `0.8.6`, and retains the ordinary service as the
no-extension control. A diff touching
`apps/db` or a `pkg_db_*` test must pass it before push. The
same rule generalizes: a new env-gated required CI suite ships with a matching
local Docker script in the same PR.

The D13 PostgreSQL streamed-delivery rail keeps server 16.4 as the compatibility
floor but requires libpq client/development files at version 17 or newer. Its
implementation PR must make both CI and `db-verify-local.sh` assert the client
version and run the new required direct-delivery suite; the prepared-parity PR
then adds its statement-resolver and prepared-delivery cases to the same local
and CI job. A newer server image must not hide an accidental client-version
dependency. The preceding libpq-consumer lease and result-status safety
prerequisites keep the current client floor. The same local database gate must
first run the catalog/EXPLAIN overlap suite and prove zero libpq calls on a
rejected live-stream overlap. The status prerequisite then injects every COPY
status, both pipeline statuses, and an unknown numeric status into every shipped synchronous,
timeout-completion, timeout-recovery, direct/prepared rows/one/command/prepare,
transaction, catalog/EXPLAIN, and silent-cleanup PGresult consumer. It requires
one current-result clear, physical close, zero subsequent
result/COPY/pipeline-exit/cancel/transaction-state/blocking-restore calls, correct first-error
or silent-Drop behavior, balanced owners/lease, and no reuse.
The Rust tool half uses one parameterized
`postgres_tool_results_fail_closed_before_followup_native_work` owner. It crosses migration
command/query and preparation command/query/prepare/describe consumers with null, all COPY,
`PGRES_SINGLE_TUPLE`, `PGRES_TUPLES_CHUNK`, both pipeline, and unknown numeric results. A non-null
result is cleared once, the connection is finished once and nulled before return, the first copied
diagnostic remains primary, and row access, rollback, deallocation, result retrieval, and every
later libpq call remain zero. Expected success and known complete error controls preserve their
current mapping and cleanup.
The same prerequisite retains Q5a's canonical PostgreSQL statement-screening owner. It crosses
Required/Forbidden top-level COPY, lowercase and comment-leading spelling, COPY after an ordinary
statement, quoted/comment/dollar-body near-misses, transaction control before later COPY, COPY
before later transaction control, Forbidden-count precedence, and unchanged SQLite behavior. The
two prohibited-order cases prove one source-ordered statement-classification pass. Every rejected
case proves zero URL-environment reads, target opens, locks, history publication, connection opens,
and libpq calls. A checked inventory
records that prepare uses `PQprepare`/`PQdescribePrepared`, migration is the only compiler-side path
that sends complete user SQL through `PQexec`, and all remaining tool SQL is fixed; that inventory
does not weaken the Rust tool fail-closed matrix above.

The direct-delivery suite crosses validation/decode/storage failure with no
timeout, time remaining, and deadline expiry on both connection and transaction
targets. It pins first-error retention, no further decode, completion-versus-
cancel SQL effects, the rows-v3 absolute-deadline/original-duration pair, and
recovery-budget use. Chunk owners report total transported rows separately from
maximum rows per `PGresult`; the latter is not asserted as a total-transport
bound. Every `PGRES_COPY_IN`/`PGRES_COPY_OUT`/`PGRES_COPY_BOTH`, both pipeline
statuses, and unknown-status injection is a fail-closed owner, including first-result, after-data, row/decode/storage error,
deadline recovery, mode failure, and Drop on connection and transaction targets.
Those owners assert one current-result clear and physical close, zero subsequent
result/COPY/pipeline-exit/cancel/transaction-state/blocking-restore calls, first-error retention,
balanced package-owner cleanup, and no reuse. Direct construction also retains a
pairwise phase-order owner with context allocation/free, lease, binder, and libpq
counters for live-state, generated-static-validation, and overlap failures. Its
option matrix checks Query payload-before-duplicate with both invalid orderings
and a valid duplicate, plus command tag rejection and the separate initial versus
post-release surface inventories. Its `one_native` region owner records zero
caller-region allocation before a valid first Row and the exact same one-clone
byte/alignment delta for singleton success, Cardinality, and every later error;
no case rewinds the arena or clones a second Row.
Direct and prepared explicit-delivery owners delay the test clock across
nonblocking enablement and require expired-before-send to produce zero
send/selector/cancel calls, exact Timeout, and blocking restoration or close.
Their result-sequence matrix also injects every ordinary error, invalid,
COPY, pipeline, and unknown status after a valid zero-row terminal. It asserts
that protocol state selects the invalid-sequence error before ordinary status
mapping, while status class still selects ordinary drain versus immediate
close. Whole/per-unit cache owners separately require the public `Delivery`
and rows/statement implementation changes to invalidate affected interface and
implementation keys once, with identical static descriptor semantics and no
runtime-mode-specific cache identity.

## Benchmarks are not tests

A benchmark measures one named performance path against a baseline or control.
It is never part of the ordinary gate, a feature integration suite, a broad
refactor gate, or a versioned-release gate. Run it locally only when the change
touches that performance path, an audit is explicitly `MEASURE-FIRST`, or the
PR makes a performance/resource claim.

Benchmarks live under `bench/` or as manual `#[ignore]` probes with an exact run
command. A normal `#[test]` must not invoke a benchmark harness or assert
wall-clock throughput/ratios. Correctness prerequisites used by a benchmark —
output parity, IR validity, allocation balance, protocol behavior — belong in
separate deterministic owner tests. The benchmark may check them before timing,
but its measurement result is not a general correctness verdict.

The 2026-08-05 audit moved the deep-pipeline and clang-IR harness invocations,
and the ThinLTO/PGO compile-time ratio checks, out of default test execution by
marking them manual. Other existing runtime measurement probes were already
ignored.

## Selection procedure

Choose the smallest test set that covers the changed boundary, then expand only
when the change crosses another boundary:

1. Identify the owner: documentation, one private implementation helper, a
   public FFI/ABI surface, compiler lowering, or a resource boundary.
2. For code changes, run the focused owner target first. For a private runtime
   helper, use a filtered library test such as
   `scripts/cargo.sh test -p align_runtime --lib par_map` rather than the entire runtime
   library test binary. For documentation-only changes, run `git diff --check`,
   then at most one directly relevant consistency or render check when the
   changed normative surface has one. Non-normative status, wording, or
   operational notes need no adversarial review and no code-test target.
3. Run the ordinary PR gate required for the change. Rust code changes use
   `scripts/test-pr.sh` as the bounded test gate, with the standard workspace
   build and applicable Clippy checks still required. Documentation-only changes
   need only `git diff --check` plus any relevant consistency or render check.
4. Add a broader target only when the changed behavior is not exercised by the
   owner target, crosses crate/ABI/linker boundaries, changes scheduling or
   resource semantics, or is unusually broad.
5. For a broad change, name and run each affected owner/resource suite. Breadth
   is not a reason to substitute an undifferentiated workspace-wide command.

Do not run a whole crate or the full workspace by reflex after a narrow change.
Do not repeat a target already covered by `scripts/test-pr.sh` unless the
focused invocation selects an additional behavior. Record the reason for every
expanded target and distinguish a product failure from a host permission,
network, toolchain, or dependency-linking limitation.

## Relevance and cost rule

Test cost is a reason to narrow the selection, not a reason to skip a meaningful
check. An additional target is meaningful when all of these are true:

- it executes the changed boundary or a direct consumer of its contract;
- it can fail for a plausible regression introduced by the change;
- it adds information not already supplied by an earlier target; and
- its result has a clear interpretation and stopping point.

If one of those conditions is false, do not run the target merely because it is
nearby in the same crate or suite. If all are true, run it even when it is
expensive: soundness, ABI/FFI, scheduler, resource-boundary, cross-platform,
and release checks can justify their cost. Benchmarks use the separate
local-only rule above.

Classify verification by scope rather than by a machine-specific wall-clock
threshold:

```text
bounded   the ordinary PR gate or a small deterministic owner target
focused   one owner regression, filtered library test, or named probe
expanded  multiple owner/resource targets needed for a crossed boundary
audit     a non-blocking workspace health inventory, never a PR or release gate
```

For every focused, expanded, or audit target added beyond the ordinary gate,
record four facts in the PR description or handoff: the changed boundary, the
plausible failure it protects against, why a smaller target is insufficient,
and why the result is worth its cost. If a target is omitted because it is
duplicative or unrelated, record that briefly when the omission could otherwise
look surprising. A host limitation is evidence about the environment, not a
product result, and must be reported separately.

### Scope matrix

| Change scope | Minimum verification | Add only when |
| --- | --- | --- |
| Documentation or policy | `git diff --check` | add the relevant consistency or render check when one exists |
| Private helper or local analysis | one filtered owner test; Rust changes also use the bounded gate `scripts/test-pr.sh` (including its workspace build) and applicable Clippy | the helper crosses a crate, ABI, linker, scheduler, or resource boundary |
| Compiler, runtime, or FFI code | focused owner test, `scripts/test-pr.sh`, and applicable Clippy | the focused target does not exercise the changed contract or the change is broad |
| Optimization or concurrency | owner correctness test and `scripts/test-pr.sh`; separately run one named local benchmark only for a changed performance path, `MEASURE-FIRST` audit, or performance/resource claim | add fresh-process, cross-platform, stress, or repeatability coverage only when that behavior is part of the changed contract or claim |
| Broad refactor or versioned release | the bounded gate and every affected named owner target | add platform/package smoke checks required by the changed release surface |

Run each selected target once per unchanged environment. Repeat only when the
target is inherently statistical, tests fresh processes or hosts, is
nondeterministic by design, or follows a code/environment change. Do not rerun
a command solely to obtain a more comforting green result, and do not use a
full-workspace command as a substitute for identifying the owner target.

## Workspace health audit

`scripts/test-full.sh` is retired, and `cargo test --workspace` is not the
health audit either. It mixes deterministic units, 184 separately linked driver
targets, generated-program fuzzing, real resources, stress loops, and
measurement probes: its long elapsed time and one aggregate verdict do not
identify which product boundary was verified, and a single environmental failure
invalidates the entire run. Worse for a detector, cargo runs test binaries one
at a time and stops the whole run at the first failing binary, so with known
failures on `main` it reports nothing about the remaining targets.

The individual tests remain available and meaningful through their crate,
target, and filter. Run named affected targets for code changes. The
whole-workspace question is answered by `scripts/run-suite-binaries.sh` below,
and its result is informational for a human: it does not block a PR, release, or
milestone, and it must not cause already-green owner targets to be rerun.

## Nightly full-suite detector

The bounded gate cannot see out-of-gate rot: three stale-assertion failures and
one silent-empty-MIR failure accumulated unnoticed on `main` before 2026-08-10.
`.github/workflows/nightly.yml` runs daily, builds the workspace once, runs
every compiled test binary concurrently through
`scripts/run-suite-binaries.sh`, and diffs the observed failures against
`scripts/known-failures.txt`.

The manifest is a strict two-direction ratchet:

```text
a failure that is not in the manifest   red, named
a manifest failure that now passes      red ("delete the line")
exactly the manifest                    green
```

Each manifest key is `<package-dir>::<kind>::<target><TAB><test>`. This stable
workspace target identity is required because executable basenames are not unique:
hyphens normalize to underscores, and separate packages may reuse a target
name. Cargo's artifact hash is deliberately excluded because it is not stable
across builds.

The second direction is the point — a fixed test may not sit in the manifest
quietly re-earning its exemption, so the line goes away in the same change that
fixes the test. A third field of `env` marks genuine environment dependence: the
test still runs and may pass or fail without changing the verdict. It is never
a cover for flakiness, because a flaky test is a bug and hiding it there removes
the only thing that would have reported it. Two synthetic test names carry
binary-level outcomes: `<binary-exit-N>` (exited without libtest naming a failed
test) and `<binary-did-not-report>` (crash, or the per-binary cap).

The budget is 30 minutes, hard, and it is per runner. The workspace outgrew
what one four-core runner can execute inside it: on 2026-09-16 the job built
for five minutes and then completed 7 of 262 binaries in the 25 minutes it had
left, with four `pkg_db_*` owners killed by the per-binary cap. `timeout-minutes:
30` cancelled the job, and a cancelled job publishes nothing — 19 consecutive
nights with no verdict (#1098). Two things follow, and neither of them is a
larger budget.

First, the suite is **sharded** across runners. `ALIGN_SUITE_SHARDS` and
`ALIGN_SUITE_SHARD` partition the run set round-robin over the longest-first
order, so each shard gets a comparable share of the measured long runners and
of the unranked bulk. The partition is a pure function of that order: identical
on every shard and every night, every binary in exactly one shard. Sharding
narrows the *run* set only. Discovery, the target-identity collision check, and
the "manifest names a target the workspace does not build" check still see the
whole workspace in every shard, and the two-way failure diff is restricted to
the targets the shard actually ran — a shard must never report another shard's
known failure as repaired. `full-suite-result` reduces the shard results to the
one signal.

Second, the budget is enforced **from inside**. `ALIGN_SUITE_DEADLINE` stops
the run, prints every binary's elapsed time (including the ones still running,
timed from the parent's launch record), and exits non-zero before the job-level
cap can cancel the job. It bounds the build phases as well, naming the phase
that consumed the budget: a cold or stalled build would otherwise reach the job
cap unobserved, and a cancelled job also skips the cache save, so the next night
starts just as cold. An overrun is therefore a named red result carrying its
own timing table, and the cache-save step still runs. No manifest verdict is
produced from an incomplete run, because most of it never executed. The
nightly's deadline is 23 minutes against a 30-minute job cap.

The runner also caps each individual binary at 15 minutes
(`ALIGN_SUITE_BINARY_TIMEOUT`) so one hang cannot cost the report on everything
else, and `ALIGN_GATE_JOBS` sets the schedule. The four-core nightly pins two
binary processes with two libtest threads each: the previous six-process,
one-thread schedule kept the cores fed but left every long binary strictly
serial, which is what pushed four `pkg_db_*` owners past the per-binary cap. It
admits measured long-running generated-program owners in longest-first order,
breaking equal ranks by the stable package/kind/name identity rather than by
Cargo's artifact ordinal, which is completion order and varies between builds.
That tie-break is what makes the partition reproducible on every runner; every
target still runs exactly once. The
4,096-node whole-program type-DAG owner checks and lowers once, then exercises
raw LLVM, optimized LLVM, and native execution from the same MIR; the three
backend consumers remain distinct without repeating an identical frontend
pass. Its per-unit twin retains all 4,096 public roots and the recursively
Move/string leaf. Interface-summary construction computes string reachability
once for the complete record graph before selecting owned-JSON roots instead
of walking every suffix from scratch; descriptor eligibility and bytes stay
unchanged. This keeps both the whole-job and per-binary bounds meaningful. A
run that needs more than the budget is worthless as a detector: exceeding it
is itself the red signal, not a number to raise, and no suite may be added
whose cost only fits by extending it.

Running `scripts/run-suite-binaries.sh` with no arguments reproduces the
nightly's judgement over the whole workspace locally, and
`ALIGN_SUITE_SHARDS=12 ALIGN_SUITE_SHARD=3 scripts/run-suite-binaries.sh`
reproduces one shard of it. The manifest is judged on the nightly's platform,
Linux x86_64: an entry `scripts/known-failures.txt` tags `Linux-only` passes on
another host, so a local run there reports it under "manifest entries that did
NOT fail". That is the host disagreeing with the manifest's platform, not a
repaired test. The nightly is a detector, not a second PR gate: a
red nightly is triaged against the manifest and does not block an unrelated PR.

`align_repl`'s two leaf owner binaries (`tests/session.rs`, `tests/e2e.rs`) are
nightly-only by design and are deliberately absent from the bounded gate's
package list: each entry they exercise is a real compile-and-link, so the suite
costs seconds rather than milliseconds, and `align-repl` is a tool over the
compiler rather than a stage inside it (`docs/impl/22-repl-plan.md` §10). They
carry no `scripts/known-failures.txt` entry and must be green.

## pkg.db owner-test harness

The `pkg.db` end-to-end suites (`pkg_db_a1`, `a2`, `callbacks`, `pool`, `q2`,
`q4a`, `q4b`, `q5b1`, `q5b2`, `q6`) share one harness at
`crates/align_driver/tests/db_harness/`. The
Rust-API suites (`q1`, `q3`, `q5a`) drive `align_driver` directly and are out of
its scope.

`db_harness` is a shared module, not a test binary: Cargo auto-discovers only
`tests/*.rs` and `tests/*/main.rs`. It deliberately does not live in
`tests/common/`, which every one of the ~184 driver binaries compiles; only the
E2E suites include it. It depends on `common` being declared first in the
including file and refers to it as `crate::common::…`.

### What it replaces

Four blocks were hand-written per suite, ~1,319 duplicated lines in total: the
eight-module package layout (72 declarations across 9 files, plus 13
`package_files` builders), 56 tool-availability guards, 55 exit-code assertions
in **four incompatible shapes**, and 87 trailing stub-counter checks encoded as
hand-numbered sentinel exit codes. Twelve assertion sites printed only stderr
and eighteen dropped the exit status, so a signal-killed child reported nothing
useful.

### Layers

```text
Layout      the 8 package modules; module() REPLACES by path; materialize()
            creates parent directories (common::Proj::write does not)
Run         check_exit / check_payload return a Mismatch; expect_* are the
            panicking wrappers; every report carries the RAW status, stdout,
            stderr, and the run label
gate        Needs::{Backend, BackendAndCc, LivePostgres}; LivePostgres ASSERTS
            under ALIGN_DB_POSTGRES_REQUIRED=1 rather than skipping
counters    the stub prints `#db-counters-begin` / name / value / … and the
            Rust table reports EVERY mismatching counter by name
parity      one program, both drivers, one compile, one child per case
fingerprint a case digest over label, runner, files, env, argv, expected exit
```

Counter checks move to the table only when they sit in the trailing epilogue of
`fn main`, which is where 87 of the corpus's 92 are. The other five are mid-run
deltas against a value captured earlier — a different assertion — and stay in
Align.

### The dual-driver parity owner

`FINDINGS.md` records `operation-matrix-completeness` at four events across
three PRs, past the three-event threshold at which CLAUDE.md requires a
mechanism rather than another checklist line. The mechanism is one parity owner
per wave, built on `db_harness::parity`:

- both drivers return `Result<pkg.db.conn, pkg.db.Error>` and both query
  constructors produce the same `pkg.db.query<P, R>`, so the driver is a runtime
  branch **inside one program** and the shared body cannot drift;
- selection is by environment variable, because `align_sema` rejects an `-> i32`
  argv `main` (argv requires `Result<(), Error>`) and argv would therefore force
  every matrix program off the exit-code protocol;
- Align `match` has no string-literal pattern, so case dispatch is an `if`/`else`
  chain whose final `else` returns the unknown-case sentinel `99`; the engine
  asserts no case reaches it;
- `ALIGN_DB_CASE=__list__` makes the program enumerate its own cases, and the
  engine diffs that list against the Rust table **in both directions, on every
  driver** — listing from one driver only would leave the other side unchecked;
- the engine sets both selectors explicitly and then derives the removals from
  the keys it just set, clearing every other inherited `ALIGN_DB_*`. There is no
  implicit default and no second hardcoded exclusion list to drift;
- divergence is declared, never implicit: `Expect::Same`, `Expect::Differs
  { why }`, `Expect::DriverOnly { why }`. The number of `Differs` rows is pinned
  by a per-table budget constant that must be raised in the same diff.

`DriverOnly` is for a row inside an otherwise shared matrix. A surface with no
cross-driver counterpart at all keeps its conventional standalone owner.

The parity engine lives in `db_harness`; each wave instantiates its table inside
its existing owner file. No new test binary and no change to
`scripts/db-verify-local.sh` or `ci.yml`.

### Pipeline retention

A parity program must use ONE compile pipeline for both drivers, and only the
per-unit + C-fixture pipeline can link the libpq stub. Converting a pair whose
SQLite member used `build_and_run_multi_with_static_descriptors` therefore drops
the whole-program static-descriptor path for that matrix. That path must be
**retained by a separate owner** in the same change; `FINDINGS.md` records
`owner-test-topology` ("Retain the whole-program execution owner") for exactly
this mistake. `pkg_db_q4b`'s
`sqlite_full_matrix_retains_the_whole_program_static_descriptor_path` is the
worked example.

### Migration equivalence

A migration must prove the same defect still fails:

1. **Backward** — `pkg_db_q4b` keeps the retired `package_files` as an oracle and
   asserts `Layout` reproduces it path by path and source by source
   (`layout_reproduces_the_pre_harness_package_files_exactly`). That pins the
   shared nine-module package layout and its order for every suite, so a later
   migration inherits the proof rather than repeating it; what each further
   suite must then show is only that its own module list and `main` are
   unchanged, which its fingerprint golden covers. Every migrated suite also
   passes unchanged.
2. **Forward** — a case-fingerprint golden over label, runner, test-owned files,
   environment, and expected exit. Hashing sources alone is not enough: a
   refactor can preserve the file set while changing the runner, environment, or
   expected code, and each of those changes what the case proves. The package
   sources are excluded from the digest — they are product code with
   their own owners, and including them would break the golden on every
   `apps/db` edit.

   The golden must be **observed, not restated**. A case is one record (`Case`,
   or the built `ParityProgram`), and the executor and the fingerprint both read
   that record: `Case::run` runs exactly what `Case::fingerprint` hashes, and
   `ParityProgram::fingerprint` reads the pipeline from `runner_id()`, the child
   environment from `case_env()`, and the modules from the ones actually
   compiled. A golden that rebuilds those inputs by hand agrees with itself and
   notices nothing. Each covered axis is confirmed by mutation: swapping a
   runner, adding a child variable, or changing an expected code must move a
   digest.
3. **Fail-open probes** — every converted assertion class has an owner that
   deliberately breaks it and requires the exact report: off-by-one counter,
   absent counter, wrong parity class, mis-declared divergence, over-budget
   divergence, one-character case-name typo, signal termination, accumulated
   multi-row failure, missing package module, and required-mode gating.
4. **Test inventory** — the post-migration name set must be a superset of the
   pre-migration set *minus explicitly folded names*, with a correspondence
   table in the PR body mapping each folded name to its new owner and case.

### Stub and counter registry

`db_harness::stubs` holds each native stub as one record: its C source, the
Align module that prints its counters, and the registry of names that module
prints. Counter names are namespaced (`pg.`, `sqlite.`, `sqlite6.`) so a program
linking several stubs can dump them all into one stdout stream.

The parser rejects a name outside the registry, `CounterExpect::eq` rejects an
expectation naming one, and one parameterized owner compares every registry
against the names actually printed by its Align module. That owner needs no C
compiler and no LLVM, so a counter added on one side and forgotten on the other
fails in milliseconds rather than surviving until someone happens to assert on
it.

A counters module is only ever added together with the C source that defines its
symbols (`Layout::with_counters`), and `Case` asserts that its `counters` list is
a subset of its `links` list, so a counters module can never reach a program
whose stub is absent.

### Deferred cells

Recorded so the gap is explicit rather than implied:

- ~~Per-case timeout owner~~ — **closed in PR-2** by
  `parity_engine_reports_a_timed_out_case_and_keeps_going`, which drives a
  genuinely hanging case and requires both that it is reported as a timeout and
  that the case after it still runs and still reports. The hang body is a serial
  LCG keyed on a run-time string length: a plain accumulator loop was recognised
  and folded by `-O2`, and the case returned instantly.
- ~~q2's hand-written live-gating copies~~ — **closed**. The rule had **five**
  spellings across the corpus, and they did not agree: `q2` tested
  `ALIGN_DB_POSTGRES_REQUIRED == "1"` while `q3`, `q5a`, and `q5b2` tested merely
  that the variable was *present*, so `ALIGN_DB_POSTGRES_REQUIRED=0` meant "not
  required" in one suite and "required" in three others. All five now call
  `db_harness::live_postgres_url`, which is the single place the two variable
  names and the meaning of "required" are spelled.
- ~~`pkg_db_a1` unmigrated~~ — **closed**. Every E2E suite is now on the harness.
- ~~`pkg_db_q5b2`'s derived layout builders~~ — **closed**. There were seven by
  the time this ran, not the five recorded earlier (the PostgreSQL lease and
  status waves each added one), plus four inline `retain`+`push` sites. All are
  `Layout` chaining now, and the suite no longer restates the package module
  list — which had already drifted once when the ninth package module landed.
- **Live-PostgreSQL identity and cleanup** splits in two, because the two live
  suites are not in the same situation.

  **`pkg_db_q5b2` — solved by naming.** It owns every object it names and never
  touches a product-fixed table, so a per-run suffix makes it concurrency-safe
  outright. Its schemas are now `align_q5b2_<pid>_<n>` and
  `pguser_q5b2_<pid>_<n>` via `db_harness::live_run_id`. The rename deliberately
  protects the C symbols that merely share the `align_q5b2` prefix
  (`align_q5b2_fake_sqlite` and friends), since rewriting those would unlink the
  program; `per_run_schema_renames_only_the_schema` pins both halves.

  **`pkg_db_q5a` — solved by isolation, with a residual.** It reads and writes
  `align_internal.migrations_v1`, the product's own history table, whose name the
  migration contract fixes and a test cannot uniquify, so naming cannot help it.
  Only a per-run database or schema can, and both consumers already provide one:
  `scripts/db-verify-local.sh` starts a disposable container per invocation and
  tears it down in a trap, and CI's `db-postgres` job supplies an ephemeral
  service.

  The residual is sharper than "concurrent runs collide". Against a **persistent**
  server q5a cannot even be re-run **sequentially**: its lifecycle drives the
  history to version 3 and leaves it `Applied`, so a second run's expectation of
  `DirtyApplying` no longer holds. That makes a shared long-lived server
  unsupported for q5a rather than merely racy, and it is why `live_run_id` is not
  retrofitted there — a per-run object prefix would change the SQL a required
  suite executes while leaving both the fixed history table and this
  re-runnability problem exactly as they are.
- **`#[ignore]`d measurement probes** in `pkg_db_q4a`, `q4b`, and `q6` carry no
  fingerprint: they parse stdout numbers rather than asserting an exit code, so
  they are not `Case`-shaped. They never run in CI, so a golden over them would
  guard code that no gate executes. Checked by hand during review.
- ~~`pkg_db_q5b2`'s live PostgreSQL owner is RED on `main`~~ — **closed**. The
  exit-13 failure was one invalid catalog statement, not a lease or migration
  regression: `postgres_meta_keys_configured`'s SQL read the CTE column
  `deferrable`, a PostgreSQL **reserved** keyword, unqualified and unquoted.
  PostgreSQL accepts it as `AS deferrable` and as the qualified
  `t.deferrable`, but rejects a bare unqualified read, so the whole statement
  was a parse error and `meta_keys_native` could never have succeeded against
  any server. The defect shipped with the catalog surface itself (#726), not
  with the lease wave (#758) that inherited the blame — the unquoted read is
  byte-identical in `apps/db/pkg/db.align` from #726 through #764. Every
  unqualified reference is double-quoted now, and the owner reaches 62.
- ~~The complete `pkg.db` owner set is not compiled by any required CI job~~ —
  **closed**. The final D14 cross-rail audit found real stale assumptions in
  `q4b`, `q5b1`, and `q6` precisely because only eight of thirteen owners ran in
  the required local/CI gate. All thirteen now run in both
  `scripts/db-verify-local.sh` and the required PostgreSQL job. The earlier
  `q5b2` addition established the measured cost baseline against a disposable
  `postgres:16.4`:
  the full 14-test suite takes **28.6 s** of test time standalone and **36.0 s**
  as the script's fourth step, for **149.7 s of CPU**. Measured in CI (#766):
  the new step costs **32 s on a PR run and 45 s on the first `main` run**,
  taking the required PostgreSQL job from 160 s to 216 s. The +56 s job delta
  overstates the step because the two unchanged neighbouring suites drifted the
  same direction on that runner (q2 57→62 s, q3 40→45 s), so **32-45 s is the
  step's own cost**. A cold-compile penalty was predicted and did not appear: a
  PR branch does not save the Cargo caches, but it still restores them through
  `restore-keys`, so it inherits `main`'s and pays no first-run rebuild.
  The final closure deliberately also runs stub- and SQLite-owned suites in
  that job: it is the one required cross-rail product gate, while individual
  cases retain their exact native/live gating.
- **Required DB owner execution is build-once/run-many.** By #881 the same
  fourteen suites had regressed to roughly 58 minutes of serial test execution
  in a roughly 60-minute service job; setup, packages, cache restore, and the
  workspace build together were only about 80 seconds. Separate Cargo test
  invocations held the target lock through each run and made the job pay the
  sum. `scripts/run-db-suites.sh` now performs one no-run build and passes the
  exact binary set to the shared concurrent runner. A single four-core CI job
  still exceeded the available CPU budget: its owner step was cancelled after
  29 minutes and the job after 30 minutes 17 seconds. The timeout was not
  raised. CI now balances the historical owner durations across four isolated
  service shards; the required result succeeds only when every shard succeeds.
  The local Docker gate retains one complete invocation, and each CI shard
  fails at 30 minutes rather than allowing a one-hour detector. The final
  sharded measurement is recorded with the implementation PR.
- **`pkg_db_q1`, `q3`, and `q5a`** remain Rust-API suites outside the harness's scope;
  their `include_str!` statics feed `Proj`-based API assertions, not a `Layout`.
  `q3` uses the shared live-gating helper above, which is the only harness
  surface that applies to it.

### Build-once/run-many is not applied to q2, deliberately

The plan expected `pkg_db_q2`'s small connect/codec/environment owners to be
folded into one env-dispatched program. They are not, and the reason is coverage
rather than arithmetic.

Each of those five owners compiles a **deliberately minimal program**, and the
minimality is the assertion. `sqlite_connect_configures_and_drops_one_native_connection`
imports `pkg.db.sqlite` alone, so it proves that the SQLite connect path links
without dragging libpq into the closure; `postgres_connect_rejects_embedded_nul_before_libpq`
proves the mirror property. Folding them into one program that imports both
drivers destroys exactly the property each one exists to demonstrate — the merged
program would pass whether or not the closures stayed separate.

The wall-clock case for merging is also weak, which is why the coverage argument
decides it. Measured locally, the suite takes 41.7 s and runs its tests in
parallel; the single longest owner is 30.5 s, and deleting all five merge
candidates outright measures 35.5 s. Merging is therefore worth at most about
five seconds. That bound is a local four-plus-core measurement and does not
transfer directly to a smaller CI runner, where the short owners are less well
hidden behind the long one — but the closure-minimality argument holds
regardless of machine.

The measurement does point somewhere useful: q2's wall clock is bounded by its
longest single owner, so the available lever is splitting that owner, not merging
the short ones. Splitting adds compiles and touches the suite's densest
assertions, so it is recorded here rather than done.

### Resource and isolation rules

Every case spawns its own process, which also isolates stub counters. Each spawn
has a wall-clock cap (default 120 s); on expiry the child is killed, the case is
recorded as a timeout, **and the remaining cases still run**. Outcomes are
collected before any assertion, so a mid-table failure never hides later rows. A
table declares `Limits` for case and child-run counts so a generated Cartesian
product cannot silently become a many-thousand-spawn suite; `run_parity`
applies the default ceilings and a table needing others calls
`run_parity_with_limits`. Every declared row must execute at least once: a
`DriverOnly` row whose driver is absent from the run set is a failure, not a
skip, because a table whose coverage silently shrinks to nothing is the failure
mode the table exists to prevent. Case names are also checked for capture-file
collisions, since the sanitiser that turns a name into a filename is not
injective.

Decisions that depend on process-global state — the live-PostgreSQL gate and the
`ALIGN_DB_*` clearing rule — are pure functions (`live_postgres_decision`,
`should_clear_env`) so they are testable without `set_var`; mutating the
environment from a parallel test is the recorded `test-global-state-isolation`
finding.

A diff touching these suites still runs `scripts/db-verify-local.sh` before
push. When Docker is unavailable that script exits 2, and the change must not be
pushed: CI is the final guard, never the discovery loop.

## Growth rule

Every new integration test must name the boundary or regression it protects.
Prefer, in order:

1. a unit test beside the implementation;
2. one focused regression in the existing owner target;
3. an end-to-end test only when the failure crosses crate, ABI, linker,
   runtime, process, or protocol boundaries.

Load, throughput, scaling, repeated-race, differential-fuzz, and resource-leak
checks are explicit change-specific tests, never ordinary smoke tests. Do not
add a new top-level integration-test binary when an existing owner target can
express the regression. Parameterize repeated semantic cases instead of
copying fixtures. A new cross-process target must justify its separate link and
startup cost. New large seed or iteration loops must be ignored by default and
document the exact owner command that enables them.

Consolidating the existing corpus is useful maintenance, but it must not
interrupt a product milestone merely to improve a test-count metric.

## Captured-process overflow fixture

The `m11_process_command` overflow owner waits for a descendant's live Unix
connection before releasing output. It then requires both `Error.Invalid` and
connection EOF after group cleanup. A wall-clock marker could be written before
the parent observed overflow, so it could report a failure on a loaded runner
even when cleanup worked. No production timeout or process contract changes.

| Fixture closure cell | Evidence owner |
| --- | --- |
| Descendant exists before overflow | Native child connects, waits for the owner's release byte, acknowledges its receipt to the owner, and only then admits output through its parent's ready pipe. Retirement after that acknowledgement avoids unread-control-byte connection resets. |
| Stdout, stderr and dual-stream overflow | One-byte-over-limit rows require Invalid plus descendant EOF; a delayed-release row retains a live connection across the former 200 ms threshold. |
| No false clean result when group termination is omitted | Removing the group signal leaves the witnessed connection live and fails the EOF assertion; closing the owner's endpoint still retires the fixture descendant. |
| Artifact and failure lifetime | The surviving test owns one short exclusive `ArtifactStage`. Compiler groups get separate 55-second work/60-second retirement deadlines; generated rows get 15/20 seconds, preserving the runtime's eight-second capture cleanup. WNOWAIT pins compiler-group leaders before signalling/reap. A connection guard shuts down its write half and observes descendant EOF on unwind. |
| Cleanup negative controls | A live row retired before normal completion must retain its caller until native timeout kills the separate group. A stalled compiler-group fixture must lose its descendant endpoint when its pinned group is retired. Immediate caller kill fails the first EOF control. Parent-stage removal is checked after all rows. |

Only the leaf owner and this verification record change. Existing native capture
state/error/reap owners and all other process tests retain their scope.

## Native allocation-counter isolation

`align_rt_alloc_count`, `align_rt_free_count`, requested-live accounting and
HTML-shell probes are process-global. A mutex held only by measuring tests cannot
exclude ordinary native allocations from other libtest workers. Every native
measurement must execute in an exact-filter child; existing argv/environment,
file, HTML-escape and regex-storage owners already provide that boundary.

The shared allocation owner replaces the seventeen `ALLOC_COUNT_LOCK` consumers
and the unisolated XML ownership owner. Production probes and counter meanings
stay unchanged. Each child runs exactly one existing body, retains its existing
allocation/cleanup assertions, and proves its counters are active before measuring.

| Closure cell | Owner evidence |
| --- | --- |
| Exact child admission and completed body | Derive the exact selector from the libtest thread name, bind it in child-only environment, and require a dedicated successful-body exit status. Zero selected tests and ordinary harness exit cannot attest completion. |
| Failure and normal Drop | First-declared completion guard exits only after body-local guards have dropped; unwinding preserves failure. Panic and deliberately omitted completion controls must not pass. |
| Timeout and artifacts | Parent exclusively acquires scratch, passes canonical child TMPDIR, and arms a bounded direct-child guard immediately after spawn. One deadline bounds polling, EINTR retries, kill and reap; parent scratch outlives the child. A stalled-body control must reach its witness before bounded retirement; immediate post-spawn unwind must leave a cached reaped SIGKILL status before scratch removal. |
| Concurrent unrelated producers | Actual foreign-thread alloc/free churn runs in the parent while the child proves fresh exact global counters and requested-live state; a bypassed process boundary must fail. |
| Same-root consumer sweep | All seventeen former lock users plus XML use the common boundary. Existing independently isolated argv, environment, whole-file, HTML and regex-storage observers retain their owners. Private-temp allocation ordering uses an exclusively acquired RAII directory. |

Focused verification runs the affected JSON, private-temp, template-HTML, R63,
XML and helper owners with normal parallel libtest execution on Linux and macOS.
No language, runtime ABI, production allocation policy or benchmark claim changes.
