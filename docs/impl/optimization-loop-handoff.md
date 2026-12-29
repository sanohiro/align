# Resuming the Align optimization loop

Paused at the owner's request after [373](373-single-builder-push.md).
Resume only when asked. This file is the entry point for a fresh session
with Claude Code, Codex or another reviewer. It requires no chat history.
The numbered experiments are evidence, not a backlog of approved changes.

## Prompt to start the next session

> Resume the optimization loop in docs/impl/optimization-loop-handoff.md.
> Read the repository instructions, establish the current baseline, and
> start with the first still-relevant candidate. Work through the entire
> loop in this session. After every accepted change or rejected trial,
> immediately choose again, and follow the rule on reading the sources. Continue
> until I stop you or no recommendation remains supported by evidence.
> Review and commit locally on one branch. Leave publication to an explicit
> request. Report progress in Japanese and write repository text in English.

## Start from a known state

1. Read `CLAUDE.md` (also `AGENTS.md`), `HANDOFF.md`, the relevant plan
   under `docs/impl/`, and `.claude/skills/align-self-review/SKILL.md`
   and its `FINDINGS.md`. Follow current instructions if they have changed.
   Read the applicable spec before inferring semantics from generated code.
2. Inspect the tree first. Preserve other people's edits, including changes
   to the reference list. Check for work left mid-trial. Compare the last
   committed decision, source and tests before reusing any local artifacts.

```bash
git status --short --branch
git worktree list
git fetch origin main
git log -10 --oneline --decorate
git log -8 --oneline -- docs/impl
git diff --stat
git diff --cached --stat
df -h .
```

3. After the previous batch has merged, use a fresh branch from
   `origin/main`, e.g. `git switch -c perf/local-index-arrays origin/main`
   in a clean tree. If interrupted mid-batch, resume that unmerged branch.
   Keep all subsequent iterations on it. Use a separate clean worktree if
   needed to isolate someone else's edits. Keep build caches shared where
   compatible. Never reset or clean a shared tree to obtain a baseline.
4. Read `docs/align-requests.md` under each of `../align-llm`,
   `../align-media` and `../align-voice`. Inspect real call sites in all
   three where relevant. Record missing consumers, pins and workload
   limits. Keep their sources, tests, build setup and Git state untouched.
   Check the repository instructions separately for request-driven work.
   An extracted kernel establishing a local gain leaves consumer verification open.

## Execute this loop directly in the active session

1. **Return to the sources.** Choosing by measurement alone is fine until
   one of the [source-reading triggers](#when-reading-the-sources-is-required)
   applies. Then reopen
   [optimization-references.md](optimization-references.md) before choosing.
   Inspect the actual upstream implementation, its guards and tests. Record
   a version or commit and source link. Check the corresponding Align code
   and recent decisions with `rg` and `git log -S`. A popular project or
   an old priority in the index is only a lead. Correct a misleading entry
   if supported by source. Check licensing before reusing any code.
2. **Find a concrete cost.** Start from ordinary generated programs and
   existing library calls. Prioritize avoidable allocation, peak live bytes,
   copies, data locality, safe alignment, SIMD opportunities, closure and
   parallel overhead, startup and linked size. Compiler cost also counts.
   Locate the responsible MIR, optimized LLVM IR, object, or runtime call.
   Choose the best remaining opportunity yourself. State the hypothesis,
   baseline, expected benefit, plausible alternatives and stop criteria.
   Do not introduce an API solely to make a benchmark win.
3. **Make the trial falsifiable.** Pick the narrow regression owner and
   include a control which must retain the old path. Follow the repository
   matrix and independent boundary review rules before changing ownership,
   cleanup, FFI, ABI, IR or multiple layers. Preserve the locked language
   rules, in particular evaluation order, IEEE results, checked failures,
   explicit allocation, purity and cleanup. Keep semantic decisions in MIR.
4. **Try each defensible variant.** Hold the inputs and unrelated layers
   fixed. Keep each diff separable. Verify emitted code and correctness
   first. Measure the isolated operation and its enclosing workload using
   the protocol below. A smaller helper can be slower in the caller.
5. **Decide.** Keep only a reproducible benefit with acceptable costs.
   Reject wrong results, unproved preconditions, noise-only wins, displaced
   work and disproportionate regressions. Investigate mixed results by
   size and execution order. Restore only your trial's hunks on rejection.
   Save decisive negative evidence and the condition for a future retry.
   No empty commit or repeated trial just to count an iteration.
6. **Close the iteration.** Review the exact diff against the matrix, run
   the self-review gates and the owning tests, and obtain independent
   inspection of the change. Fix valid findings across the same class and
   retest the affected slice. Stage explicit paths, inspect the staged
   patch and `git diff --cached --check`, then commit the reviewed work in
   English. Record the source, conditions, results, caveats and decision
   once in the relevant implementation note. Avoid per-commit handoff edits.
7. **Go straight back to step 1**, including after a rejection. A commit,
   progress message, exhausted shortlist or context rollover is not a stop
   signal. No timer, recurring job, separate scheduled run or request to
   approve the next iteration. Give concise progress updates during work.
   Check active processes and new output at least once per minute. Continue
   unrelated viable trials if one is blocked. Stop when the owner asks or
   after a fresh source and workload pass leaves no defensible recommendation.
   At a hard external blocker preserve actual progress and the first unverified
   step. Never treat an incomplete test or review as a pass.

Each iteration ends locally. Only a separate owner instruction authorizes
pushing, updating a PR or merging a batch. Then follow the current review,
database scope, `scripts/pre-pr.sh` and `scripts/open-pr.sh` procedures in
`CLAUDE.md`. No release or Homebrew change is implied. Keep automatic macOS
jobs limited to final distribution builds. Use the local Mac for arm64 work.

### When reading the sources is required

Owner rule, in force for the whole loop. Before choosing the next candidate,
return to [optimization-references.md](optimization-references.md) and read the
actual source of the relevant projects when any of these holds:

- two accepted improvements in a row gained less than 3 % on their target
  measurement;
- two trials in a row were rejected;
- the profile no longer shows a clear cause with a share of 10 % or more;
- the conclusion "no recommendation remains" is about to be drawn.

Write into the plan document a link pinned to a version or commit, how Align
differs, and whether a trial is worthwhile. Do not merely imitate the source.
Measurement still decides what is kept. Check the four conditions at the end of
every iteration, after a context rollover as well.

### Compile the consumers

Run `check-per-unit` over all consumer sources with the old and the new compiler
and compare exit codes and diagnostics. This found programs which 0.14 to `main`
rejected with "cannot certify" and which no owner test covered.

### Waiting for an owner decision

The MIR boundary replays the move and escape analysis of HIR which the checker
has just analysed (`checked_hir_body_facts_are_valid`). It is about 45 % of the
analysis time of large units. The [validation ledger](19-hir-validation-ledger.md)
requires the replay, so skipping it is a change of the safety strategy. Proposal:
a certificate type which only the checker can build lets release builds skip the
replay of unmodified HIR, while debug and test builds always replay.

No workflow runs the library tests of `align_runtime` on AArch64, apart from the
process and admission filters of `scripts/test-process-native.sh` and
`scripts/test-client-admission.sh`. The nightly suite is x86-64. The runtime has
NEON kernels in `lib.rs`, `json_string.rs`, `json_number.rs`, `str_find_any.rs`,
`str_split.rs` and, since plan 425, `float_text.rs`, and a change which breaks one
stays green everywhere but on an Apple silicon machine. Proposal: the ARM64 leg,
which has built the test binary already, runs
`scripts/cargo.sh test -p align_runtime --lib --locked` whole; it takes seven
seconds here. It was not added inside the loop, because a new workflow step can
only be proved on the runner.

The float text of plan 425 holds its digits as a block on AArch64 only, against the
rule that hand-written vector code ships for both architectures. The block for
x86-64 needs SSE2 steps (Zmij has them) and a measurement on that target, which
emulation on this machine cannot give: two copies of the same code differed there
by -9 to +25 %.

## Repeatable comparison

Use `scripts/cargo.sh`, the pinned Rust toolchain and LLVM 22. Save a
baseline before editing. This example reproduces the isolated first
candidate from a fresh checkout on macOS arm64. It also works without
the optional local measurement archive.

```bash
set -e
trial=$(mktemp -d)
git rev-parse HEAD > "$trial/base"
export ALIGNC_CACHE=off
export MACOSX_DEPLOYMENT_TARGET=11.0
scripts/cargo.sh build --locked --release --workspace
cp target/release/alignc "$trial/before"
cp target/release/libalign_runtime.a "$trial/fixed.a"
cat > "$trial/ids.align" <<'ALIGN'
pub fn ids(borrow values: array<f64>) -> array<i64> {
  mut all: array_builder<i64> := array_builder(values.len())
  mut id := 0
  loop {
    if id >= values.len() { break }
    all.push(id)
    id = id + 1
  }
  ids := all.build()
  return ids
}
ALIGN
emit_ids() {
  local arm="$1"
  local flags=(--profile release --target-cpu baseline --no-rt-lto --export ids)
  "$trial/$arm" emit-obj "$trial/ids.align" "$trial/$arm.o" "${flags[@]}"
  "$trial/$arm" emit-llvm "$trial/ids.align" --stage optimized "${flags[@]}" > "$trial/$arm.ll"
  grep -E 'target triple|call .*@align_rt_array_builder_' "$trial/$arm.ll"
  shasum -a 256 "$trial/ids.align" "$trial/$arm" "$trial/$arm.o" "$trial/fixed.a"
}
emit_ids before
```

After the candidate is implemented, in the same shell run the relevant
owners and compare. Run the two driver targets in full for the local
index candidate. Select other owners for other experiments.

```bash
scripts/cargo.sh test --locked -p align_mir --lib
scripts/cargo.sh test --locked -p align_driver --test m12_array_builder --test buffer_donate
scripts/cargo.sh build --locked --release --workspace
cp target/release/alignc "$trial/after"
emit_ids after
git diff --check
```

- Record the two revisions or patch, source hashes, host, compiler, flags,
  target triple, minimum OS in objects and final links, ISA and runtime
  archive. For this example expect `arm64-apple-macosx11.0`. Discard a run
  if deployment targets differ. A shell flag alone did not prevent a past
  mismatch. On other hosts use identical native settings on both sides.
- For a compiler trial link both object sets against the same saved runtime.
  For a runtime trial emit objects once and relink against the two archives.
  Check optimized call sites, bounds checks, vector and tail code and linked
  text with the matching LLVM tools. A vanished call alone proves no speedup.
- Compare every result and failure first, including zero, singleton, cutoff
  neighbors, large and malformed inputs. Include adversarial distributions,
  ties, floating-point edge cases and fallback paths when applicable.
  In a separate instrumented link count allocations, requested and peak live
  bytes, resizes and frees. Check lifetimes, retained input and cleanup order.
- In uninstrumented binaries warm up, alternate AB and BA, consume outputs,
  match setup and teardown and avoid competing builds. Start with 16 pairs.
  Report medians, paired `100 * (after / before - 1)` and each order. Repeat
  close results. Separate CPU time, wall time, startup and cold/warm compile
  times where relevant. Report small-input losses and code growth alongside
  gains. Keep timing out of correctness tests.
- Save compact sources, commands, versioned results and a short decision.
  Remove disposable binaries, dumps, temporary worktrees and logs after
  verifying ownership and active use. Check free space. A future session
  must be able to reconstruct the comparison from the committed explanation.

## First candidates to recheck

### Local index generation before sorting

[374](374-local-index-arrays.md) is a reviewed proposal only. No compiler
change or measured win yet. In `../align-llm/src/native_sampling.align`
find `if limit > 128`. The first builder produces ascending token IDs, then
`sort_by_key` ranks by the negated score. [367](367-array-prefix-copy.md)
already addresses the second builder. [287](287-counted-array-builders.md)
handles whole-function factories. Confirm the first loop still pays for
builder pushes before investing.

- Inspect `crates/align_mir/src/counted_builder.rs` and
  `lower_block_contents` in `crates/align_mir/src/lib.rs`. Try sharing the
  exact fill emission from `counted_builder::lower` for the four adjacent
  statements in a block, before `lower_prefix`. Use the original index slot,
  `HeapAllocBuf` and `PtrStore`, then `MakeDynArray` through `bind_local`.
  Preserve the final index and individual cleanup bits. See the matrix for
  the exclusions. Any mismatched proof takes the ordinary path.
- Add positive and negative coverage to `m12_array_builder`, including
  equality and greater-or-equal exits, nested scopes, owning inputs, fresh
  versus reassigned slots, projections, slices, regions, guard changes and
  side effects. Check generic whole-unit and cache replay. Extend
  `buffer_donate` for named sort with and without donation, repeated
  construction and early exits. Verify malformed-HIR owners from 374.
- Alongside `ids` above build a guarded case that observes the final index
  and an extracted ranking case including bounded insertion, sort and
  prefix selection. Cover 128 and 129, ties, masks, random and ordered
  inputs, signed zeros and NaNs. Compare stable output and each returned
  ID. Check that a stack header removal saves no heap allocation. In full
  ranking isolate the ID header from the prefix header and sort buffers.
  Keep only if the combined evidence warrants it.
- Optional local files in `$(git rev-parse --git-common-dir)/align-measurements-373-375`
  include `ids374` and an untested owner patch. Copy the harness into the
  trial directory, inspect it against current sources and set
  `export ALIGN_FIXED_RUNTIME="$trial/fixed.a"` in the environment. Use
  `python3 "$trial/ids374/compare.py" prepare "$trial/before"` then
  `python3 "$trial/ids374/compare.py" compare "$trial/after" 16` on macOS
  arm64. Always regenerate the baseline. Check the patch with
  `git apply --check` and inspect it before adapting. A different clone
  can recreate these cases from the description above.

### Task groups

1. Investigate adjacent implicit `Stmt::TgWait` and `Stmt::TgEnd` in MIR.
   `align_rt_tg_end` already joins before cleanup. Recheck all five sites,
   including nested scope exit and `process.exec?` failure-only cleanup.
   Preserve explicit `Rvalue::TgWaitResult`, fallibility, reverse cleanup,
   panic behavior and ordering before local Drop and arena teardown.
   Review the matrix before editing. Inspect `inspect_process_exec_try`
   and run task group, progress, owned capture and result owners. Measure
   emitted calls and text first. The redundant empty check does not imply
   a second lock or actual join.
2. Profile `TgEntries::claim` for repeated multi-item drains. If meaningful,
   test reusing a claimant's temporary vector. Keep singleton claims free
   of allocations, bound retained bytes and verify nested callbacks, late
   helpers, error order, uneven work, one and many workers and cleanup.
   These are leads, not decisions. Restart source discovery after each.

## Evidence to consult before repeating a trial

- [352](352-stable-merge-trials.md), [353](353-builder-read-address.md)
  and [370](370-task-completion-lock.md) record rejected merge, builder
  read and lock changes. Reopen only with a changed cost or hypothesis.
- [367](367-array-prefix-copy.md) and [368](368-numeric-slice-put.md)
  contain the corrected matched-target comparisons. [371](371-task-chunk-storage.md)
  records task allocation tradeoffs. [372](372-packed-byte-puts.md)
  covers RGB packing and scalar tails. [373](373-single-builder-push.md)
  covers positive-stride heap pushes, including the singleton tradeoff.
- An interrupted session should leave the last decision, commit, current
  hypothesis, variants tried, exact baseline, reproducible command, owner
  and review status, and the next unverified action. Update this entry
  point at a batch boundary if needed. Keep the full decision with its plan.
