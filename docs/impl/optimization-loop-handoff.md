# Resuming the Align optimization loop

This file is the entry point for a fresh session with Claude Code, Codex or
another agent. It requires no chat history. The numbered plans beside it are
the evidence. They are not a backlog of approved changes.

## Where the loop stands

The owner ended the last session on 2026-12-30, after
[plan 440](440-xml-by-the-document.md). No trial is open and nothing after 440
was begun. Resume only when asked.

The branch `perf/local-index-arrays` began at `1710f33c`, the merge of pull
request 1489. It carries plans 374 to 440 and, after them, the
[closure of the whole batch](#cells-which-every-plan-closes). The owner asked to
publish and merge it. This file is part of that branch, so look at the real state
first. `ed445368` is plan 440:

```bash
git fetch origin
git merge-base --is-ancestor ed445368 origin/main && echo "merged: begin a branch from origin/main"
gh pr list --state all --limit 5
```

Every plan has its rule, owner tests, measurements, sources and rejected trials
in its own document. Each was reviewed once by an independent reader, and the
findings were fixed in the commit after it. All plans below were kept.

| Plan | What changed | Main result, Apple M1 |
| --- | --- | --- |
| 374 to 382 | Compiler: local index arrays, builder headers, small tagged values, block copies, shared producer checks, dominator tree, numbered solver | `prompt_verifier_smoke` of align-llm compiles in 65.7 s instead of 211.4 s |
| 383 to 399 | Runtime and packages: HTML, XML calls, NFC, CSV, SSE, WebSocket, KV, multipart, DB rows, OpenSSL lookup, builders, arenas, JWT, S3 | in each document |
| 400 to 404 | Compiler: table hash, loop walks, parameter transport, aggregate copies, escape facts | align-llm, all units, 72.2 s before 401 and 40.5 s after 408 |
| [405](405-settled-move-walks.md) | Move diagnostics come from the settled walks | compile of align-llm 51.1 to 46.7 s |
| [406](406-decided-drop-guards.md) | Decided drop guards leave no blocks | `dev` compile 22.9 to 22.3 s |
| [407](407-shared-transport-answers.md) | The answers about aggregate transport are shared | 42.6 to 41.1 s |
| [408](408-validate-lowered-mir-once.md) | Unchanged MIR is validated once before lowering | 41.3 to 40.5 s |
| [409](409-split-in-blocks.md) | Separators of a text are found by blocks | 100 separators 1,170 to 558 ns |
| [410](410-decimals-in-place.md) | Integers are written where they stay | 1,000 of 2 digits 16.1 to 8.3 µs |
| [411](411-shortest-float-digits.md) | Shortest digits of a float by Schubfach | 1,000 `f64` 56.4 to 22.8 µs |
| [412](412-json-rows-in-one-pass.md) | Arrays of JSON records in one pass | 1,000 rows 138 to 62 µs |
| [413](413-one-record-decoder.md) | One decoder for every JSON record | three integers 156 to 61 ns |
| [414](414-short-arrays-on-the-stack.md) | Short arrays of a field are staged on the stack | record of three arrays 426 to 233 ns |
| [415](415-json-numbers-in-one-pass.md) | JSON numbers in one pass | 1,536 `f64` 45.9 to 19.1 µs |
| [416](416-json-key-comparison.md) | A JSON key is compared without a call | 1,000 rows -4 to -12 % |
| [417](417-template-text-on-the-stack.md) | The text of a template begins on the stack | `json.encode` of three integers 100 to 72 ns |
| [418](418-decimal-words.md) | Integers are written as whole words | 1,000 records 48.8 to 44.7 µs |
| [419](419-local-builder-storage.md) | The text of a local builder begins on the stack | 25 words 354 to 238 ns |
| [420](420-structural-header-audit.md) | Builder headers in the frame beside any operation | text beside `json.encode` 130 to 88 ns |
| [421](421-short-text-copies.md) | Short pieces are copied without a call | 4,000 bytes in pieces 4.1 to 2.0 µs |
| [422](422-framed-json-text.md) | A JSON string and a field name in one step | 1,000 records 42.9 to 29.3 µs |
| [423](423-json-field-loads.md) | An integer field is read by a load of its width | the same 29.3 to 24.8 µs |
| [424](424-arena-in-the-frame.md) | An arena begins in the frame | empty block 16.6 to 3.8 ns |
| [425](425-float-digits-in-one-block.md) | Float digits are written as one block, AArch64 only | 1,000 `f64` of two decimals 29.2 to 17.7 µs |
| [426](426-float-digits-with-one-product.md) | Float digits are found with one product | one `f64` 18.6 to 12.0 ns |
| [427](427-json-number-arrays.md) | JSON arrays of numbers in one loop | `i64` below 1,000, 7.0 to 4.5 ns each |
| [428](428-integer-digit-count.md) | Digits are counted from the length in bits | the same 4.5 to 3.0 ns |
| [429](429-json-string-escapes-in-place.md) | JSON escapes are written where they stay | 44 bytes with ten quotes 59.8 to 17.2 ns |
| [430](430-json-string-arrays-in-one-loop.md) | JSON arrays of strings in one loop | short strings 5.4 to 2.3 ns |
| [431](431-json-string-unescape.md) | JSON escapes are read from one look at a block | 25 lines of code 2,098 to 798 ns |
| [432](432-json-short-strings.md) | The end of a short JSON string without a branch on its length | 1 to 7 bytes 14.6 to 7.6 ns |
| [433](433-small-json-documents.md) | Small `json.doc` without storage for its nodes | a log event 186 to 119 ns |
| [434](434-json-integers-by-words.md) | JSON integers by words | 1 to 8 digits 12.7 to 7.1 ns |
| [435](435-short-decimal-rounding.md) | Short decimals are rounded without impossible cases | `7.3`, 14.1 to 7.7 ns |
| [436](436-json-floats-by-words.md) | JSON float digits by words | 1 to 8 digits on both sides 23.2 to 15.2 ns |
| [437](437-json-bytes-by-branches.md) | JSON bytes by branches | `u8` 6.2 to 4.5 ns |
| [438](438-json-rows-by-whole-keys.md) | JSON rows compare whole keys with the row before | three integers 45.2 to 31.3 ns |
| [439](439-csv-cells-in-place.md) | CSV cells are read in place | 2,000 rows of four types 171 to 88 µs |
| [440](440-xml-by-the-document.md) | XML by the document and by blocks | walk of a 229 KB listing 1,858 to 459 µs |

## Prompt to start the next session

> Resume the optimization loop in docs/impl/optimization-loop-handoff.md.
> Read the repository instructions, establish the current baseline, and
> start with the first still-relevant candidate. Work through the entire
> loop in this session. After every accepted change or rejected trial,
> immediately choose again, and follow the rule on reading the sources. Continue
> until I stop you or no recommendation remains supported by evidence.
> Review and commit locally on one branch. Leave publication to an explicit
> request. Report progress in Japanese and write repository text in English.

## Leave alone

These belong to the owner or to other work. Do not commit, revert, stash or
delete them.

- `docs/impl/optimization-references.md` has an uncommitted rewrite by the owner
  in the main worktree. Read the file as it is there. Stage explicit paths only,
  and use no `git add -A`, `git stash`, `git checkout .` or `git reset --hard`.
- The worktrees `align-hir-view-authority`, `align-http-stream-base`,
  `align-nightly-borrow` and `align-product-process` beside this repository.
- The stashes `sync-backup-20261025-before-pull` and `parked K1 plan 61; do not
  resume without user authorization`.
- Docker containers which the session did not start itself. `bcon-nix` belongs
  to another project, which starts and removes it.
- The consumers `../align-llm`, `../align-voice`, `../align-media`,
  `../align-pipeline` and `../align-edit` are read only. Pull them with
  `git pull --ff-only` before a survey if their trees are clean.

## Begin a session

1. Read `CLAUDE.md`, `HANDOFF.md`, the plans near the candidate and
   `.claude/skills/align-self-review/SKILL.md` with its `FINDINGS.md`. Follow
   them where they have changed since this file was written. Read the applicable
   specification before inferring semantics from generated code.
2. Inspect the tree. Look for work left in the middle of a trial.

```bash
git status --short --branch
git worktree list
git log -10 --oneline --decorate
git diff --stat
df -h .
```

3. If the last batch is merged, begin a new branch from `origin/main`. The
   uncommitted reference list does not hinder `git switch -c NAME origin/main`
   unless that file has changed there. Work on one branch until it is published.
4. Read `docs/align-requests.md` under each of `../align-llm`, `../align-media`
   and `../align-voice`, and look at real call sites where they matter.

## Execute this loop directly in the active session

1. **Return to the sources.** Choosing by measurement alone is fine until
   one of the [source-reading triggers](#when-reading-the-sources-is-required)
   applies. Then reopen
   [optimization-references.md](optimization-references.md) before choosing.
   Inspect the actual upstream implementation, its guards and tests. Record
   a version or commit and source link. Check the corresponding Align code
   and recent decisions with `rg` and `git log -S`. A popular project or
   an old priority in the index is only a lead. Check licensing before
   reusing any code.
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
   fixed. Keep each diff separable. Verify correctness first. Measure the
   isolated operation and its enclosing workload. A smaller helper can be
   slower in the caller.
5. **Decide.** Keep only a reproducible benefit with acceptable costs.
   Reject wrong results, unproved preconditions, noise-only wins, displaced
   work and disproportionate regressions. Restore only your trial's hunks on
   rejection. Save decisive negative evidence and the condition for a retry.
6. **Close the iteration.** Go through the
   [cells which every plan closes](#cells-which-every-plan-closes), run the
   self-review gates, the owning tests and the mutations, and commit explicit
   paths in English. Then have one fresh independent reader inspect the commit
   without building. Fix all valid findings in one commit with a ledger of
   finding and fix, and retest the affected slice. Mind the
   [limit of three such commits](#review-and-publish) for a branch.
7. **Go straight back to step 1**, including after a rejection. A commit,
   progress message, exhausted shortlist or context rollover is not a stop
   signal. Give concise progress updates during work. Stop when the owner asks
   or after a fresh source and workload pass leaves no defensible
   recommendation. Never treat an incomplete test or review as a pass.

Each iteration ends locally. Only a separate owner instruction authorizes
pushing, updating a pull request or merging. No release or Homebrew change is
implied.

### Cells which every plan closes

The branch of plans 374 to 440 has 32 commits of fixes, nearly all after a review. A few change
working code: a walk over types without a size (`83cebb73`), chunk framing which arrives in parts at
the work limit (`f188a551`), an array whose storage a sort keeps (`f4b24337`), a copy which reads the
original of its slot (`09a161f2`), loops whose shape was changed (`6ba10f33`). Nearly all other
findings are one class, **what a replaced form leaves behind**: a text which still describes it, an
owner which no longer reaches the decision, a target which kept it, an input which it served better.
Close these cells before the review, not in it:

| Cell | Question | How |
| --- | --- | --- |
| Other texts | Which plan, design document with its `ja` mirror, roadmap, ledger or comment names or describes what is gone? | `sweep.sh gone BASE`, then search for the words which describe the old way. An old plan keeps its history and gets a line "**Current ...:** plan N" at its head |
| The plan itself | Does every rule, limit, count and time hold for the code as committed, after the last fix too? | Read the rule table beside the code. Take a table of times from one run of the final build |
| Reach of the owners | Does a test run each branch, width, sign, length, place in a block, limit and refusal of the change? | `sweep.sh uncovered`, then the mutations |
| Features | Does the only owner need `alloc-count`, which no gate turns on? | A default test holds the values. The plan names the other |
| Other targets | Has each form for one architecture a counterpart or a stated reason, and a test beside the plain form? | The table below, and a Linux container |
| The slowest input | What became slower: the smallest, the longest, quoted, escaped, signed, refused, the first of a kind? | A case in the set for each. The way which was left is the first candidate |
| Refusals and storage | In which order are errors and limits found, what is published, what is freed, what does a growth or a bounded builder do? | Owner tests which count allocations |
| Shared helpers | Who else calls what was moved or changed? | `rg`, and compare the sets of all callers |
| Programs | Does a compiler change keep every verdict, diagnostic and object of the consumers? | `check-per-unit` and `emit-obj` over their sources, before and after |

**The whole batch, 1710f33c to its end.** These passes ran over the complete diff once more, after
the reviews of the single plans:

- `sweep.sh gone` finds 208 names which the code has lost. Seven documents still gave them as
  current and are corrected. What it still lists has a note at its head, tells what was there
  before, or is a dated record, except for one row of the owner's reference list.
- `sweep.sh uncovered` with `alloc-count` leaves about 170 of 6,650 added lines of the runtime, and
  none which decides anything: functions which run at compile time, sizes which no allocation can
  have, descriptors which no compiler output has, failures of OpenSSL and children which abort.
  It found two cells without an owner, which have one now: a body limit inside of a line of events
  (387) and a field name which does not fit into a bounded builder (422).
- The same for the compiler, by the library tests of its crates and 17 suites of the driver, leaves
  50 added lines: tables which are made with another hash, and refusals of malformed input.
- `linux.sh test` runs the library tests of the runtime on ARM64 and on emulated x86-64. All pass,
  but for eight which the emulator cannot run.

| Code for one architecture | Plan | AArch64 | x86-64 | Any other | Owner, which compares with a plain form |
| --- | --- | --- | --- | --- | --- |
| `equal_bytes` in `str_split.rs` | 409 | NEON | SSE2 | bytes | `block_masks_name_exactly_the_equal_bytes` |
| `marks` in `block_search.rs` | 439, 440 | NEON | SSE2 | bytes | `block_looks_find_the_first_needle` |
| `json_special_lanes` in `json_string.rs` | 431, 432 | NEON | SSE2 | bytes | `json_short_run_ends_at_the_first_special`, `json_specials_follow_one_another` |
| The digits of a float in `float_text.rs` | 425 | one block | the writer of plan 411 | as x86-64 | `float_text_agrees_with_the_standard_formatter` runs both |
| JSON escapes, `json_body_in_place` in `lib.rs` | 429, 430 | in place | AVX2 or SSE2 after a look; a short text without escapes in place | bytes | `write_json_str_all_paths_match_byte_by_byte_oracle`, `json_string_is_escaped_where_it_stays`, `json_scalar_array_is_a_loop_over_single_values` |

All other plans of the runtime work on words and tables, the same for every target. No form of
x86-64 was timed.

### When reading the sources is required

Owner rule, in force for the whole loop. Before choosing the next candidate,
return to [optimization-references.md](optimization-references.md) and read the
actual source of the relevant projects when any of these holds:

- two accepted improvements in a row gained less than 3 % on their target
  measurement;
- two trials in a row were rejected;
- the profile no longer shows a clear cause with a share of 10 % or more;
- the conclusion "no recommendation remains" is about to be drawn.

Every rejected trial counts, also one which reworks the same plan. Write into the
plan document a link pinned to a version or commit, how Align differs, and
whether a trial is worthwhile. Do not merely imitate the source. Measurement
still decides what is kept. Check the four conditions at the end of every
iteration, after a context rollover as well.

**State: the second condition holds.** The sources were last read for plan 440
(pugixml, quick-xml and roxmltree, linked there). The last three trials after that
reading were rejected: a whole reference of XML inlined, one function for the
numbers of both bases, and the mark of a word in a function of its own. Read the
sources of the next area before choosing plan 441.

## Next candidates

None of these has been tried. Measure the cost again before a trial. The sizes are
estimates from profiles of the last plans.

| Candidate | Where | Evidence |
| --- | --- | --- |
| Rows of `json.scan` compare whole keys too | `align_rt_json_scan_next` calls `parse_object`, which keeps no keys from the row before | Rows of an array gained 25 to 35 % from this in plan 438 |
| The width of a field is checked once for an array, not for every row | `field_width` in the readers of rows and of numbers | A few checks for each value of a row of about 31 ns |
| Columns of `pkg.csv` without zeroing | `align_rt_csv_decode_soa_v1` takes them from `alloc_zeroed` and writes every value | About 2 % of a table of integers |
| A JSON string with escapes read once, into the free space of the arena | `json_long_string` finds the end, `json_unescape_to` reads it again | Plan 431; a string with an escape costs 2 to 4 times one without |
| The first block of an arena which outgrows its frame | `alloc_in_new_block`, plans 395 and 424 | About 50 ns for `malloc` and `free` of a small document |
| Integers of mixed sizes written without a class for each size | `write_decimal_words`, set `json-encode-integers` | Random lengths are mispredicted; the reader had the same cost before plan 434 |
| A name and an integer of a record in one reservation | `json_encode_object` | Two checks of the room for each field |
| Clean blocks of a long JSON string four at a time | `first_json_special` | 950 bytes take 43 to 58 ns |
| A table of powers for `f32` | `scaling` in `float_text.rs`, plan 426 | 0.3 to 0.6 ns for each `f32`, for 2 KB |
| `parse_decimal_i64` by words | `json.doc` and the text to integer calls | One byte at a time |
| A string which does not leave its function in the frame | MIR and `align_codegen_llvm` | About 13 ns for its allocation and release |
| Adjacent implicit `Stmt::TgWait` and `Stmt::TgEnd` | Five places in `crates/align_mir/src/lib.rs` | `align_rt_tg_end` joins already. Keep `Rvalue::TgWaitResult`, fallibility, cleanup and panic order |
| A vector for each drain of several tasks | `TgEntries::claim` | Unmeasured |
| Compile time | `infer_return_provenance`, `EscapeCheck::solve_flow` | The largest parts left in align-llm besides the replay below |

Not looked at yet: percent encoding, `from_utf8`, `rng` shuffling, time formats,
regular expressions, `group_by` and dictionaries, HTTP header lookup, the start of
gzip, BLAKE3 and the copy loops of `pkg.db`. `http_serialize_core` was looked at and
reserves its exact size already. What is left of an XML walk is `next` and the
allocation of each owned result.

The list "What to try next" in the reference file is done: commit `3b9c1a11` made
those changes. Its row on the structural indexer of simdjson names
`json_decode_index`, which plan 412 removed. The file is the owner's to correct.

## Trials not to repeat without a new reason

Every plan lists its own under "Not kept". These would be tempting again.

| Trial | Why it lost |
| --- | --- |
| A block look at short things: strings of four bytes (432), names of XML (440) | The mask crosses from a vector to a general register before the next step can begin: +77 % and +17 to +44 % |
| A choice without a branch where the next step waits for its result: the sign of a float (435), the five names of references (440), digits behind the point by words (436) | Slower also in random order, up to +37 %. It pays where nothing waits for the choice, as in the end of a short string (432) |
| Everything inlined, or everything in functions (427, 439, 440) | 3 to 23 % slower either way. Decide for each function by measurement |
| `memchr` behind the first sixteen bytes of a cell (439) | Texts of 20 to 45 bytes +46 % |
| A larger slot of an arena in every frame (424) | Faster from 24 to 100 elements, but each frame with a block grows by 512 or 1,024 bytes. A slot only for functions on no cycle of calls would be another plan |
| 128 bytes for the text of a builder, or storage for a named capacity (419) | 200 and 400 bytes slower; the finish then copies |
| Room for the longest float before its text is known (427) | 3 to 5 % slower |
| `BorrowState` shared until written (409) | Nearly every copy is written at once: 0.4 % |
| Merge, builder read and task lock variants ([352](352-stable-merge-trials.md), [353](353-builder-read-address.md), [370](370-task-completion-lock.md)) | Noise, or slower in the caller |

## Build and test

Homebrew's Cargo comes first in `PATH` here and lays the target directory out in a way
which the driver tests do not find. `rustup`'s `stable` is broken. Use 1.96.1:

```bash
export PATH=$HOME/.rustup/toolchains/1.96.1-aarch64-apple-darwin/bin:$PATH
export BLAKE3_INCLUDE_DIR=$HOME/.local/align-blake3/include
export LIBRARY_PATH=$HOME/.local/align-blake3/lib
export ALIGNC_CACHE=off MACOSX_DEPLOYMENT_TARGET=11.0
scripts/cargo.sh build --release --locked -p align_runtime -p align_driver
```

`target/release/alignc` is then the compiler of the tree. The `alignc` in `PATH` is
the released one. `alignc build main.align` writes `main` and has no `-o`. It refuses
to link after an edit of the runtime until it is built again.

For a change of the runtime, all of these, in parts at the same time where the machine
allows:

```bash
scripts/cargo.sh test --release --locked -p align_runtime --lib
scripts/cargo.sh test --locked -p align_runtime --lib
scripts/cargo.sh test --release --locked -p align_runtime --lib --features alloc-count
CARGO_TARGET_DIR=target/clippy scripts/cargo.sh clippy --locked --workspace --lib --bins -- -D warnings
scripts/lint-ratchet.sh
```

The driver tests link programs against more libraries:

```bash
export PATH=/opt/homebrew/opt/libpq/bin:$PATH
export LIBRARY_PATH=$LIBRARY_PATH:/opt/homebrew/opt/openssl@3/lib:/opt/homebrew/lib:/opt/homebrew/opt/libpq/lib
scripts/cargo.sh test --locked -p align_driver --test std_xml --test pkg_csv
```

`scripts/run-suite-binaries.sh` runs every test binary of the workspace: 365 binaries, about
13 minutes here after the build.
For a change of the compiler also run `check-per-unit` over all consumer sources with
the old and the new compiler and compare exit codes and diagnostics. This once found
programs which `main` refused with "cannot certify" and no owner test covered.

## Measure

The programs and scripts of plans 405 to 440 are in
`.git/align-measurements-405-440/` of the main worktree, with a `README.md`. They are
not part of the repository, so another clone has to write its own from the tables of
the plans. They find the repository from their own place, set the environment above
and keep results in `$ALIGN_BENCH` or in `align-bench` of the temporary directory. Remove
that directory when a plan is done.

```bash
T=.git/align-measurements-405-440
$T/bench.sh build before xml csv json-records    # the tree before the edit
$T/bench.sh build after xml csv json-records     # the tree after it
$T/bench.sh compare xml 5 before after           # ns of each case, best of 5, alternating
$T/bench.sh profile xml w_svg                    # the hottest functions of one case
```

`ALIGN_REPO=/path/to/worktree` builds another tree. The sets are `xml`, `csv`,
`json-floats`, `json-integers`, `json-number-kinds`, `json-records`, `json-keys`,
`json-small-docs`, `json-doc`, `json-doc-large`, `json-strings-doc`,
`json-strings-decode`, `json-strings-random`, `json-strings-escapes` and
`json-encode-integers`. A new case is a function and a line of `main` in the
program of its set, and a word in `names`.

- Build `before` first. Both versions must have the same program: after a new case
  build both again.
- Two builds of the same source differ by 1 to 2 % on an M1. Code which only moved
  differs by up to 6 %, tight NEON loops by up to 10 %. A few cases have two speeds,
  such as `p_tiny`. Take a result below that for nothing.
- Time nothing while a build, a test or another agent's build is running.
- For a compiler trial compare `emit-obj` of the consumers in user seconds, objects
  and diagnostics as well. For a runtime trial count allocations and look at the size
  of small inputs too.
- Report medians or best of runs, small-input losses and code growth beside the gains.
  Keep timing out of correctness tests.

## Mutations

Change one condition at a time and see whether a test finds it. This found more gaps
in the owners than any other step.

```bash
$T/mutate.sh crate xml.rs $T/mutations/xml.py             # xml.rs or block_search.rs alone, 3 s each
$T/mutate.sh tree WORKTREE csv.rs $T/mutations/csv.py csv # any other file of the runtime, 50 s each
```

The second form edits the file in a worktree of your own and puts it back. Make one
with `git worktree add --detach DIR HEAD`. A list is a Python file with
`M = [(name, old text, new text), ...]` and `KNOWN`, the names which no test can find.
There are lists for `xml.rs`, `block_search.rs`, `csv.rs`, `json_number.rs`,
`json_string.rs`, `float_text.rs` and `lib.rs`. Each old text must be in the file once.

## Sweep

```bash
$T/sweep.sh gone BASE                                        # names lost since BASE which a text still uses
FEATURES=alloc-count $T/sweep.sh uncovered BASE align_runtime # added lines which no library test runs, 80 s
$T/linux.sh test amd64                                       # runtime tests on Linux, arm64 or emulated amd64
$T/linux.sh remove amd64                                     # its container
```

`BASE` is the commit before the plan or before the branch. A line which is not run is a
question, not a defect: read it, and add a case where it decides something.

## Pitfalls

- Benchmark data without a pattern needs the high bits of the generator, `s / 65536 % k`.
  The low bits of an LCG repeat, and the branch predictor learns them. Signs in every
  second element are a pattern too.
- A harness which times a writer into a local buffer has to read the buffer afterwards
  with `black_box(&mut out)`, or the compiler removes the stores.
- Splitting a small helper out of a hot loop can cost 13 % in a caller which was not
  the target. Measure all sets which share a module.
- `cargo test` takes one name filter before `--`. The rest go behind it.
- The runtime does not build for x86-64 on this Mac itself, because of its C
  dependencies. `linux.sh` builds and tests it in a container. Times from there say
  nothing: two copies of the same code differed by -9 to +25 %.
- Two runs of the runtime tests at the same time can take a port from each other. A
  server test then fails with status 53. Run it again alone.
- Never run `cargo fmt`. The tree is not formatted with it, and it changes 170 files.
- A long gate needs a session of its own with default signals:
  `python3 -I $T/session.py LOG DIRECTORY COMMAND...`. Under `nohup` or `&` the tests
  of the signal owners fail.
- The build and test of the whole workspace needs 25 to 60 GB in `target`, and again as
  much in another worktree. Look at `df -h` before it. `target/debug/incremental` can be
  deleted when no build runs.
- `alloc-count` runs print panics of `scoped_output_frees_or_transfers_once`. They are
  part of that test.
- Tests which crash on purpose leave macOS crash reports and sometimes probe children.

## Review and publish

One independent reader inspects each plan, without building. Its findings are fixed in
one commit whose message has a ledger of finding and fix. Record the reviewed commit and
the verdict.

`scripts/pre-pr.sh` stops when three or more commits after the first of a branch have a
subject which begins with `fix`, unless a commit which changes a document under
`docs/impl` has the trailer `Closure-Matrix-Reopened: <axis>`. A branch with one fix
commit for each plan reaches that after three plans. So publish after one or two
plans, or do what the rule asks for: name the class which the reviews keep finding,
close it over the whole diff at once, and commit that with the trailer. This batch had 32
of them and did the second. Its class and matrix are
[above](#cells-which-every-plan-closes).

A batch is published only when the owner asks for it.

1. The whole suite, `scripts/run-suite-binaries.sh`, on the last commit which changes
   code. `scripts/db-verify-local.sh` with Docker if `apps/db` or a `pkg_db_*` test
   has changed.
2. The main worktree is never clean, because of the owner's reference list. Make a
   branch in a worktree of your own and work from there.
3. `scripts/new-review-log.sh` writes the frame of the review log. Its verdict must be
   true for the whole range. Then
   `scripts/pre-pr.sh --reviewer ID --review-log FILE --findings-fixed -- OWNER COMMAND`
   on the final commit, in a session of its own.
4. Push, then `scripts/open-pr.sh --title TITLE --body-file FILE`. It opens a draft.
   `gh pr create` is not allowed. After CI has passed, mark it ready and merge it with
   a merge commit.

## Defects found and not fixed

They were there before the plans, or lie outside of them.

- `rows.to_soa()` on a `slice<Struct>` passes `alignc check`, and then fails in
  `alignc build` with "passed checking but failed HIR validation at the MIR boundary",
  rejected by `body_only_metadata_is_valid`:

```align
P { x: i64, y: i64 }

fn total(rows: slice<P>) -> i64 {
  arena {
    s := rows.to_soa()
    return s.x.sum()
  }
}
```

- `json.decode` takes `-0` for a field of `u8`, `u16` and `u32`, and refuses it for
  `u64`.
- A CSV header with more than 1,024 columns and an empty or repeated name among the
  first 1,024 is refused as `LimitExceeded`. Step 5 of the validation order in
  [`pkg-design/csv.md`](pkg-design/csv.md) says that the earlier name error wins.
- `align_rt_builder_init_stack` is declared with `captures(none)` for its arena, but
  the header which it writes keeps that pointer. No wrong code was seen.
- `fs_read_tests::fifo_readers_complete_after_one_writer_closes` fails about once in 25
  runs on macOS. `c_layout_raw_fields::fixed_numeric_fields_cross_c_storage_and_values`
  can pass its deadline when the machine is busy.
- 57 library tests of the runtime need the feature `alloc-count`, and no gate turns it
  on. Among them are the only owners of what a refused JSON record frees.
- `cargo doc` with `-D warnings --document-private-items` has errors for links to
  private items.
- The message of `d60e4bf2` has wrong numbers for two lists. `a86d2c13` corrects them.

## Waiting for an owner decision

- **Replay at the MIR boundary.** It repeats the move and escape analysis of HIR which
  the checker has just made (`checked_hir_body_facts_are_valid`), about 45 % of the
  analysis time of large units. The [validation ledger](19-hir-validation-ledger.md)
  requires it, so skipping it changes the safety strategy. Proposal: a certificate type
  which only the checker can build lets release builds skip the replay of unmodified
  HIR. Debug and test builds always replay.
- **Runtime tests on ARM64.** No workflow runs the library tests of `align_runtime` on
  AArch64, apart from the filters of `scripts/test-process-native.sh` and
  `scripts/test-client-admission.sh`. The nightly suite is x86-64. The NEON forms in
  `lib.rs`, `block_search.rs`, `json_string.rs`, `str_find_any.rs`, `str_split.rs` and
  `float_text.rs` are therefore tested on Apple silicon only, or by hand in a container.
  Proposal: the ARM64 leg, which has built the test binary already, runs
  `scripts/cargo.sh test -p align_runtime --lib --locked` whole. It takes seven seconds
  here. A workflow step can only be proved on the runner.
- **x86-64 forms.** The float block of plan 425 and the escapes in place of plans 429
  and 430 exist for AArch64 only, against the rule that hand-written vector code ships
  for both. The other targets keep their former writers, two to three times slower for
  floats. SSE2 steps are known (Zmij has them), but they need a measurement on a real
  x86-64 machine.
- **The sign of a float.** Reading it by a branch is 0.3 to 2.5 ns faster where signs
  have a pattern and 0.5 to 2 ns slower where they have none (plan 435). The branch
  was kept. Embeddings are the case which would gain from the other choice.
- **One review commit for each plan.** Either smaller branches, or a rule which counts
  fix commits for each plan instead of each branch.
