# Resuming the Align optimization loop

This file is the entry point for a fresh session with Claude Code, Codex or
another agent. It requires no chat history. The numbered plans beside it are
the evidence. They are not a backlog of approved changes.

## Where the loop stands

Plans 374 to 440 came with pull request 1492, the reference list with 1493, plans 441 to
455 with 1494, plans 456 to 489 with 1495 on 2027-01-01, and [plan 490](490-llvm-23.md) with 1496. 1497, from another session, has
faster paths of the runtime for x86-64. Plans 491 to 507 came together in the pull request after it, on 2027-01-02. What follows is local until
the owner asks for a pull request. Only the [tools](#measure) of the loop are not in the repository. See where the next trial goes on:

```bash
git fetch origin
git log --oneline -5 origin/main
git branch --no-merged origin/main --sort=-committerdate
gh run list --workflow nightly.yml --limit 3
```

Look at the first nightly run of `main` after 2027-01-01 before the next trial. Six tests in three files had been wrong since
1495 and were found only while 1496 was made (`c_layout_raw_fields`, `fallible_buffer`, `m12_array_builder`): a loop which
is there twice, and a unit which is not checked again. The 135 test programs of the driver which look
at generated code or at the cache most have run since, the other 208 of 343 have not, so the nightly run may show more of the same kind.

**The compiler needs LLVM 23 now, and nothing older.** See [Build and test](#build-and-test).

| Of the [present way of working](#how-the-loop-goes) | State |
| --- | --- |
| Baseline | Small programs beside C and Rust, and real programs: [2026-12-31](468-survey-of-generated-code.md#baseline). The older one of [real programs](456-survey-of-real-programs.md#baseline) |
| List of candidates | [That of the libraries](500-survey-of-the-libraries.md) now. [The second](468-survey-of-generated-code.md#candidates-in-order), 21 of them, 18 done. [The first](456-survey-of-real-programs.md#candidates-in-order) is done |
| Trials since the last measurement | Three, [505](505-random-numbers-in-the-program.md) to [507](507-crc32.md). [Measured after 504](468-survey-of-generated-code.md#after-plans-501-to-504) |
| Next | The owner asked on 2027-01-02 for a new survey with work which was not measured yet, requests over HTTP with JSON above all, and then the trials again |

The [order of what counts](#what-counts) changed on 2026-12-31, after plan 467: the speed of the generated
programs is the purpose now, no longer the time of a build.

All plans were kept. [Their results](#results-since-plan-374) are at the end. Each has its
rule, owner tests, measurements, sources and rejected trials in its own document.


## Order of work from 2027-01-01

The owner has set this order. All of it goes on one branch, without waiting for an answer between the steps. Nothing is pushed before the owner asks.

1. Finish plan 498 with its review, and plan 499.
2. Go once through the cases which are more than 10 % slower than the faster one of C and Rust: 68 after plan 495. Measure them again first, and divide
   them into language with pipelines, and `core` with `std`. Of the language only what is far behind and has a form which real programs use is changed. None
   left is not the aim. What stays goes into the candidate table with its reason. A candidate without an effect is recorded as rejected, and the next one follows.
3. Then measure all small and real programs again, write the result down, and report shortly.
4. Go on with the libraries `core` and `std`. First measure which of their functions take the time of real programs, and order the candidates by that. What
   step 2 has left for the libraries goes into the same table. For each candidate read how open source does it (simdjson, memchr and others), and
   name the source in the plan. Real programs come before small measurements.

## Prompt to start the next session

> Resume the optimization loop in docs/impl/optimization-loop-handoff.md.
> Compare that file with the real state of the branch first. Then go on in the
> order of "How the loop goes": a survey if there is no list of candidates, or
> the next candidate from the top of the list. Continue until I stop you,
> without asking whether to go on. Commit locally only. Push and open pull
> requests only when I ask. Report progress in Japanese and write repository
> text in English.

## Leave alone

These belong to the owner or to other work. Do not commit, revert, stash or
delete them.

- `CLAUDE.md` and four new `docs/impl/process-*.md` are uncommitted in the main worktree
  and are not of the loop. Read them as they are there. Stage explicit paths only,
  and use no `git add -A`, `git stash`, `git checkout .` or `git reset --hard`.
- The worktrees `align-hir-view-authority`, `align-http-stream-base`,
  `align-nightly-borrow` and `align-product-process` beside this repository.
- The stashes `sync-backup-20261025-before-pull` and `parked K1 plan 61; do not
  resume without user authorization`.
- Docker containers of others. `bcon-nix` belongs to another project, which starts
  and removes it. `align-loop-arm64` and `align-loop-amd64` are those of the loop.
  So is a worktree in a temporary directory: it holds a build, and can go once its
  commits are merged and `git status` shows nothing in it.
- The consumers `../align-llm`, `../align-voice`, `../align-media`,
  `../align-pipeline` and `../align-edit` are read only. Pull them with
  `git pull --ff-only` before a survey if their trees are clean.
- `.git/align-measurements-405-440/` holds the only copy of the [tools](#measure). Add
  to it, and delete nothing.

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

3. Choose the branch as above. Uncommitted files do not hinder
   `git switch --no-track -c NAME origin/main` unless they have changed there. Work on
   one branch until it is published.
4. Read `docs/align-requests.md` under each of `../align-llm`, `../align-media`
   and `../align-voice`, and look at real call sites where they matter.
5. Record the findings of the pull request which was merged last in
   `.claude/skills/align-self-review/FINDINGS.md`, by the rules in that file, together
   with the first plan of the new branch. It goes up to 1497.

## What counts

Owner rule of 2026-12-31. It goes before older texts here and in the plans.

**The purpose is the speed of the generated programs, libraries included**: what is written in Align and compiled
is fast. The time of a build must not become worse than it is. New work on it waits until no candidate for the speed
of programs is left.

| Order | Area |
| --- | --- |
| 1 | `core`, and the code generated for the language, both alike. `core`: text (search, comparison, `split`, `trim`, concatenation, numbers to and from text, UTF-8, `template`), `buffer`, `builder`, `array_builder`, `bytes`, arenas. The language: pipelines, lambdas, `soa`, `vec`, `mask` and SIMD, loops, arrays and slices, bounds checks, arithmetic and conversion of integers and floats, `par_map` |
| 2 | `std`: `json`, then `file`, then `http`. For the last two also fewer system calls and fewer copies |
| 3 | The rest of `std`, and `pkg` |

**Pipelines, lambdas, `soa` and `vec` count most even if no real program uses them.** The same holds for text and
`buffer`. "It takes no time in the real programs" is no reason to put such a candidate off or to reject it. A use in
a real program is a point in favor.

Pipelines are the way in which Align is meant to be written. So each of these is looked at:

- `map`, `where`, `reduce`, `sum`, `any` and `all`, `sort`, `group_by`, `to_array`, `to_soa` and the others, alone
  and in chains.
- A chain is one loop and makes no array in between.
- It is as fast as a `loop` written by hand and as the same work in C or Rust. What is slower is a candidate.
- Which inputs are vectorized: slice, array, a column of an `soa`, an array of records, an array of texts, for each
  type and width of the elements.
- A lambda which uses variables around it leaves no call.
- `par_map` is not slower than one thread for a small input, and gains with the cores.

The allocator of the system stays in the generated programs. mimalloc was measured (tokenizing 7 % less) and is
**refused by the owner**: a program may be linked with a C library which brings its own mimalloc. Two of them in one
process can corrupt memory. Make fewer allocations instead.

## How the loop goes

Owner rule of 2026-12-31. It goes until the owner stops it, and nobody is asked whether to go on.
A survey makes a list of candidates, trials work through it from the top, and an empty list begins
the next survey.

### Survey

1. **Measure.** Two things, both kept with numbers, commands and versions as the baseline of everything
   which follows:
   - Small programs for each area of [what counts](#what-counts), beside the same work written plainly in C
     (`clang -O2`) or Rust (`release`). Use what is in `bench/` first, and add only what is missing. Look at the
     generated code too: is each loop vectorized which should be?
   - The real programs: where does the time of a run go in align-llm, align-pipeline and the work of
     align-media and align-voice on the CPU?
2. **Read the sources of other projects**, deeply, not their descriptions, where a difference has to be
   explained. Begin with [optimization-references.md](optimization-references.md) and add others which may
   help. Check licensing before reusing any code. Do not merely imitate a source.
3. **Write one document** in `docs/impl` with about fifteen candidates in order. For each: the source,
   linked at a fixed version, and how Align differs; where it acts and how far it is from C or Rust there;
   whether a real program has it; the gain to expect, the work, the danger, and a cheap way to measure the most
   which can be gained. What was [rejected before](#trials-not-to-repeat-without-a-new-reason) stays
   out unless there is a new reason.
4. **Order it** by the effect on the small programs times certainty, divided by work, in the order of the areas. A use
   in a real program counts in favor. What needs a decision of the owner goes into a table of its own.
5. Report the table of differences from C and Rust and the first five in a few lines, and go on without
   waiting for an answer.

### Trials

1. Take the first candidate of the list. **Measure the most which can be gained first.** If that is
   small, record the rejection without building the thing, and take the next one.
2. Hold the inputs and unrelated layers fixed. Follow the repository matrix and boundary rules before
   changing ownership, cleanup, FFI, ABI, IR or several layers. Preserve the locked language rules, in
   particular evaluation order, IEEE results, checked failures, explicit allocation, purity and cleanup.
   Keep semantic decisions in MIR. Introduce no API solely to make a benchmark win.
3. **Decide.** Keep only a reproducible benefit with acceptable costs. Reject wrong results, unproved
   preconditions, noise and disproportionate regressions. Restore only the hunks of the trial. Record
   the evidence and the condition for a retry in the plan, or in the
   [table of trials](#trials-not-to-repeat-without-a-new-reason) if there is no plan.
4. What is kept gets a plan of its own with its rule, owner tests, measurements and links. Close the
   [cells of every plan](#cells-which-every-plan-closes), run the self-review gates and the owning tests
   as far as [the rule on checks](#how-much-to-verify) goes, and commit explicit paths in English. Then
   one fresh independent reader inspects the commit without building. Fix all valid findings in one
   commit with a ledger of finding and fix.
5. After every result, bring the order and the estimates of the list up to date, and the rows of this
   file.
6. **After every five trials measure the small and the real programs again**, and report the change of both from
   the baseline.
7. When the list is empty, begin the next survey.

A commit, a progress message or a context rollover is not a stop signal. Never treat an incomplete test
or review as a pass. A session which must end in the middle writes here the last commit, the hypothesis,
the variants tried, the baseline with its command, the state of the review and the next step.

Each result stays in local commits. Pushing, pull requests and merging need a request of the owner each
time. No release or Homebrew change is implied.

### How much to verify

Owner rule of 2026-12-31, in force for the whole loop. It goes before every other text on checks,
here and in older plans.

1. The whole suite (346 programs of the compiler, `scripts/run-suite-binaries.sh`) runs for a release
   only: not after an improvement, and not after the fixes of a review.
2. An improvement is checked by the tests which own the changed part, and no others. Select them by
   name, so that they end within a few minutes. The fixes of a review are checked in the same way.
3. If a change of the compiler needs its output compared, compare a sample of the consumer sources,
   not all of them.
4. No mutations as a rule. Only a change to memory safety or ownership may have them, at three places
   at the most.
5. One comparison of a benchmark before and after the change. A second one only if the difference is
   small and not clear.
6. One heavy build or test at a time. No other one beside it.

One exception to 2: a change which concerns the whole compiler or the whole runtime, and only such a
one, is checked by all unit tests of the changed crate, a few driver tests which use the change, and a
comparison of a sample of the consumer sources. The whole suite does not run in this case either.

Remove copies of the tree and look for processes which a check has left as soon as it is done.

### Cells which every plan closes

The branch of plans 374 to 440 has 33 commits of fixes, nearly all after a review. A few
change working code: a walk over types without a size (`83cebb73`), chunk framing which
arrives in parts at the work limit (`f188a551`), an array whose storage a sort keeps
(`f4b24337`), a copy which reads the original of its slot (`09a161f2`), loops whose shape
was changed (`6ba10f33`). Nearly all other findings are one class, **what a replaced form
leaves behind**: a text which still describes it, an owner which no longer reaches the
decision, a target which kept it, an input which it served better. Close these cells before
the review, not in it:

| Cell | Question | How |
| --- | --- | --- |
| Other texts | Which plan, design document with its `ja` mirror, roadmap, ledger or comment names or describes what is gone? | `sweep.sh gone BASE`, then search for the words which describe the old way. An old plan keeps its history and gets a line "**Current ...:** plan N" at its head |
| The plan itself | Does every rule, limit, count and time hold for the code as committed, after the last fix too? | Read the rule table beside the code. Take a table of times from one run of the final build |
| Reach of the owners | Does a test run each branch, width, sign, length, place in a block, limit and refusal of the change? | Read the branches of the change beside its owner tests |
| Features | Does an owner need `alloc-count`? A run of `-p align_runtime` alone leaves it out | Run that owner with the feature. A test without the feature holds the values |
| Other targets | Has each form for one architecture a counterpart or a stated reason, and a test beside the plain form? | The table below. A Linux container with the owner tests by name, if the change has a form for one architecture |
| The slowest input | What became slower: the smallest, the longest, quoted, escaped, signed, refused, the first of a kind? | A case in the set for each. The way which was left is the first candidate |
| Readers of a shape | Which later pass or validator asks for the form of the code and not for its meaning: a block with one edge, a statement at the start of its block, two which follow each other? | Read what runs after the change. A program for each, in which exits, turns of a loop or two paths meet. Plan 443 refused valid programs with `std.shm`, and none of the 801 sources of the consumers has such a one |
| Refusals and storage | In which order are errors and limits found, what is published, what is freed, what does a growth or a bounded builder do? | Owner tests which count allocations |
| Shared helpers | Who else calls what was moved or changed? | `rg`, and compare the sets of all callers |
| Programs | Does a compiler change keep verdicts, diagnostics and objects of the consumers? | If its output may change: `check-per-unit` or `emit-llvm` over a sample of their sources, before and after |

Plans 374 to 440 were closed by these cells once more, over their complete diff. The lines
which no test runs, about 170 of 6,650 in the runtime and 50 in the compiler, decide nothing:
sizes which no allocation can have, descriptors which no compiler output has, children which
abort. The library tests of the runtime pass on Linux, on ARM64 and on emulated x86-64, but for
eight which the emulator cannot run. This is the code for one architecture:

| Code for one architecture | Plan | AArch64 | x86-64 | Any other | Owner, which compares with a plain form |
| --- | --- | --- | --- | --- | --- |
| `equal_bytes` in `str_split.rs` | 409 | NEON | SSE2 | bytes | `block_masks_name_exactly_the_equal_bytes` |
| `marks` in `block_search.rs` | 439, 440 | NEON | SSE2 | bytes | `block_looks_find_the_first_needle` |
| `marks_of_64` in `block_search.rs` | 460 | NEON | four SSE2 masks | bytes | `a_look_at_64_bytes_marks_each_needle` |
| `block` in `near_text.rs` | 488 | NEON | SSE2 | bytes | `blocks_agree_with_their_form_without_vectors` |
| `json_special_lanes` in `json_string.rs` | 431, 432, 441 | NEON | SSE2 | bytes | `json_short_run_ends_at_the_first_special`, `json_specials_follow_one_another` |
| The digits of a float in `float_text.rs` | 425 | one block | the writer of plan 411 | as x86-64 | `float_text_agrees_with_the_standard_formatter` runs both |
| JSON escapes, `json_body_in_place` in `lib.rs` | 429, 430 | in place | AVX2 or SSE2 after a look; a short text without escapes in place | bytes | `write_json_str_all_paths_match_byte_by_byte_oracle`, `json_string_is_escaped_where_it_stays`, `json_scalar_array_is_a_loop_over_single_values` |

All other plans of the runtime work on words and tables, the same for every target. No form of
x86-64 was timed.

## Areas which no plan has looked at

[What counts](#what-counts) decides where to look. The [first survey](456-survey-of-real-programs.md) holds the list and what it left out. Neither it nor plans 441
to 455 looked at the areas below. The plans which did are in brackets. Read them
before a survey: percent and form encoding (146, 155, 156, 167, 169, 177 to 179), UTF-8 (147,
316, 342, 364), `rng` (126, 175), time formats (119, 130, 213), regular expressions (127, 301,
341, 355, 357), `group_by` and dictionaries (263, 296, 313, 319), HTTP heads (310, 336), the
copy loops of `pkg.db` (391, 392), the start of gzip (124, 226) and BLAKE3 (264).
`http_serialize_core` was looked at and reserves its exact size already. What is left of an XML
walk is `next` and the allocation of each owned result.

The list "What to try next" in the reference file is done: commit `3b9c1a11` made
those changes. Its row on the structural indexer of simdjson names
`json_decode_index`, which plan 412 removed. The file is the owner's to correct.

## Trials not to repeat without a new reason

The plans list their own, from 431 on under "Not kept", before that in the text of the
decision. These would be tempting again.

| Trial | Why it lost |
| --- | --- |
| A block look at short things: strings of four bytes (432), names of XML (440) | The mask crosses from a vector to a general register before the next step can begin: +77 % and +17 to +44 % |
| A choice without a branch where the next step waits for its result: the five names of references (440), every digit behind the point by words (436) | +20 to +37 %, in random order too. It pays where nothing waits for the choice, as in the end of a short string (432). The sign of a float has [both sides](#waiting-for-an-owner-decision) |
| Four blocks of a clean JSON string answered for at once, as [memchr](https://github.com/BurntSushi/memchr/blob/2.7.6/src/arch/generic/memchr.rs#L171-L206) does for one byte, from the second block on or after 128 bytes (after 442) | 950 bytes -3 to -6 %, 2 KB -8 to -12 %, but 20 to 80 bytes +10 to +13 % and lines of 79 bytes up to +31 %. A block has seven vector operations and the M1 does four in a cycle, so the loop is limited by them and not by the way to a general register. A processor with fewer vector units may differ |
| Everything inlined, or everything in functions (427, 439, 440) | 3 to 23 % slower either way. Decide for each function by measurement |
| `memchr` behind the first sixteen bytes of a cell (439) | Texts of 20 to 45 bytes +46 % |
| A larger slot of an arena in every frame (424) | Faster from 24 to 100 elements, but each frame with a block grows by 512 or 1,024 bytes. A slot only for functions on no cycle of calls would be another plan |
| 128 bytes for the text of a builder, or storage for a named capacity (419) | 200 and 400 bytes slower; the finish then copies |
| Room for the longest float before its text is known (427) | 3 to 5 % slower |
| `BorrowState` shared until written as a whole (409) | Nearly every copy is written at once: 0.4 % of the instructions of `emit-llvm`. By tables it is plan 452 |
| Another order of the functions in `infer_return_provenance` (after 445) | Each function is walked 1.0 times, in align-pipeline 1.07 times |
| `freeze` for each scalar of a payload (after 448) | Machine code 0 to +0.6 %. The backend removes what the IR seems to do |
| No inlining of functions with a large result behind a pointer (after 449), to keep their copies out of the callers | align-pipeline: machine code +6 %, work of the compiler +2 %. align-llm -0.3 % and -1.8 %. The many loads and stores of the IR come from SROA and mostly vanish in the backend |
| The number of digits from a table instead of a multiplication (after 445) | Mixed lengths up to +25 % |
| The width and the place of a field checked once for an array of records (after 453). The checks were left out altogether, for the most which could be gained | Set `json-records`: 2 to 5 % less in most cases, 12 % for records of many fields, columns 6 % more. What a check once for each array leaves of that is less |
| Fewer than eight digits of `str.parse_i64` as one word (386) | Slower for lengths which repeat. `pkg.csv` has it, because the lengths of its cells differ |
| Merge, builder read and task lock variants ([352](352-stable-merge-trials.md), [353](353-builder-read-address.md), [370](370-task-completion-lock.md)) | Noise, or slower in the caller |

## Build and test

The compiler moved to LLVM 23 on 2027-01-01 ([plan 490](490-llvm-23.md)). **LLVM 23 is the minimum toolchain**: an older one does not
build it, and there is no second path for one. On macOS `brew install llvm@23`, on Debian and Ubuntu the packages `llvm-23-dev`,
`clang-23`, `libclang-rt-23-dev` and `lld-23` of apt.llvm.org. `scripts/cargo.sh` finds both. Who sets the place by hand uses
`LLVM_CONFIG` and `LLVM_SYS_231_PREFIX`.

Homebrew's Cargo comes first in `PATH` here and lays the target directory out in a way
which the driver tests do not find. `rustup`'s `stable` is broken. `env.sh` of the
[tools](#measure) selects 1.96.1 and the libraries which the build and the programs of the
driver tests need. The shell of an agent may forget variables between two calls, so begin
each call with this line, before every command of this file:

```bash
T=/Users/hiro/Projects/align/.git/align-measurements-405-440; . $T/env.sh
```

Without the tools, set the same by hand:

```bash
export PATH=$HOME/.rustup/toolchains/1.96.1-aarch64-apple-darwin/bin:/opt/homebrew/opt/libpq/bin:$PATH
export BLAKE3_INCLUDE_DIR=$HOME/.local/align-blake3/include MACOSX_DEPLOYMENT_TARGET=11.0
B=/opt/homebrew
export LIBRARY_PATH=$HOME/.local/align-blake3/lib:$B/opt/openssl@3/lib:$B/lib:$B/opt/libpq/lib
```

Build with `scripts/cargo.sh build --release --locked -p align_runtime -p align_driver`.

`target/release/alignc` is then the compiler of the tree. The `alignc` in `PATH` is
the released one. `alignc build main.align` writes `main` and has no `-o`. It refuses
to link after an edit of the runtime until it is built again.

Test what owns the change, selected by name, one command after the other. Leave the name out only for
a change which concerns the whole crate, see [the rule on checks](#how-much-to-verify):

```bash
scripts/cargo.sh test --locked -p align_runtime --lib -- json                 # `--features alloc-count` if an owner counts
scripts/cargo.sh test --locked -p align_sema --lib -- borrow
scripts/cargo.sh test --locked -p align_driver --test pkg_csv                 # the driver tests which own it
CARGO_TARGET_DIR=target/clippy scripts/cargo.sh clippy --locked -p align_runtime --lib -- -D warnings
scripts/lint-ratchet.sh
```

`scripts/run-suite-binaries.sh` runs every test binary of the workspace, those of the runtime
with `alloc-count`: 365 binaries, about 13 minutes here after the build. It is for a release. The nightly run does
the same on x86-64 Linux. The gate of a pull request, `scripts/test-pr.sh`, has no test of the
runtime and few of the driver, so a green pull request says nothing about them.

For a change of the compiler which may change its output, compare a sample of the consumer
sources with `consumers.sh` [below](#measure). This once found programs which `main` refused with
"cannot certify" and no owner test covered.

## Measure

The programs and scripts of plans 405 to 490 are in
`.git/align-measurements-405-440/` of the main worktree, with a `README.md`. They are
not part of the repository, so another clone has to write its own from the tables of
the plans. They read `env.sh` themselves. They work on the main worktree, or on another
one with `ALIGN_REPO=/path/to/worktree`. Builds and results go to `$ALIGN_BENCH`, or to
`align-bench` in the temporary directory. Remove `align-bench` when a plan is done, not
the tools.

```bash
$T/bench.sh build before xml csv json-records    # the tree before the edit
$T/bench.sh build after xml csv json-records     # the tree after it
$T/bench.sh compare xml 5 before after           # once: ns of each case, best of 5, alternating
$T/bench.sh profile xml w_svg                    # the hottest functions of one case
```

The small programs beside C and Rust are in the repository, [`bench/areas`](../../bench/areas/README.md).
`$ALIGN_BENCH/toolchains/base2` holds the compiler and the runtime of their baseline, `p490` those of `main` after plan 490, the tree before the next trial:

```bash
$T/keep.sh NAME                                           # the compiler of the tree to $ALIGN_BENCH/toolchains/NAME
B=$(cd $ALIGN_BENCH && pwd -P)/toolchains
python3 bench/areas/run.py --only 'buffer|loop' --alignc $B/NAME/alignc --csv > NAME-1.csv
python3 $T/areas.py NAME-1.csv NAME-2.csv                 # each area beside the faster of C and Rust
```

`$T/areas` has the tables of the last measurement.

Random programs found what no reader and no owner test did. After a change of checks in loops run
`$T/fuzz/nests.py OLD NEW ROUNDS SEED`, and for views of bytes `$T/fuzz/bytes.py ALIGNC ROUNDS SEED`. Some seconds are enough
for a hundred functions.

`base2` was built in the worktree `$ALIGN_BENCH/base-tree`. Keep it: `alignc` refuses to link once the source of
the runtime beside which it was built has changed, so a compiler of this tree cannot build a program after the next
change of the runtime. `ALIGNC=FILE apps.py build VERSION` builds the real programs with another compiler.

The real programs are measured with `apps.py`, as in the [baseline](456-survey-of-real-programs.md#baseline), and
with `count.py ROUNDS VERSION,VERSION [NAMES]`, which counts instructions and cycles. Workloads `media_*` and `voice_*`
are the CPU work of align-media and align-voice.
`trials/build_switches.py` builds align-llm from nothing with one compiler whose parts are switched off by
`TRIAL`, and prints instructions, peak memory and whether the bytes are the same. Compare instructions: the time
of a build varies by a second. Keep `align-bench/apps` and `align-bench/toolchains` between plans.

The sets are `xml`, `csv`, `json-floats`, `json-integers`, `json-number-kinds`,
`json-records`, `json-keys`, `json-small-docs`, `json-doc`, `json-doc-large`,
`json-strings-doc`, `json-strings-decode`, `json-strings-random`,
`json-strings-escapes`, `json-strings-one`, `arenas`, `exits`,
`records`, `json-encode-integers`, `json-encode-random`, `json-encode-records`, `builder-writes`, `text-literals`, `short-search`, `empty-texts`
and `clones`. A new case is a function and a
line of `main` in the program of its set, and a word in `names`.

For a trial in the compiler:

```bash
$T/consumers.sh keep before                                       # the compiler of the tree, before the edit
$T/consumers.sh keep after                                        # and after it
$T/consumers.sh verdicts before after 12                          # check-per-unit of every 12th consumer source
$T/consumers.sh time ../align-llm/src/main.align 2 before after   # emit-obj of all units, user seconds, objects
```

- Build `before` first. Both versions must have the same program: after a new case
  build both again.
- Two builds of the same source differ by 1 to 2 % on an M1. Code which only moved
  differs by up to 6 %, tight NEON loops by up to 10 %. A few cases have two speeds,
  such as `p_tiny`. Take a result below that for nothing.
- Time nothing while a build, a test or another agent's build is running.
- For a runtime trial count allocations and look at the size of small inputs too.
- Report medians or best of runs, small-input losses and code growth beside the gains.
  Keep timing out of correctness tests.

## Mutations

Not a step of the loop. Only for a change to memory safety or ownership, at three places at the
most, see [the rule on checks](#how-much-to-verify). They change one condition at a time and show
whether a test finds it. Write a list with those places only.

```bash
$T/mutate.sh crate xml.rs LIST                            # or block_search.rs or json_string.rs, 3 s each
$T/mutate.sh tree WORKTREE csv.rs LIST csv                # any other file of the runtime, 50 s each
```

The second form edits the file in a worktree of your own and puts it back. Make one
with `git worktree add --detach WORKTREE HEAD`. It must have the change which is tested:
commit first, or bring it over with `git diff HEAD -- crates | git -C WORKTREE apply`.
A list is a Python file with `M = [(name, old text, new text), ...]` and `KNOWN`, the
names which no test can find. Remove the worktree afterwards.
There are lists for `xml.rs`, `block_search.rs`, `csv.rs`, `json_number.rs`,
`json_string.rs`, `float_text.rs` and `lib.rs`. Each old text must be in the file once.

## Sweep

`gone` belongs to every plan. The others are for a question which reading does not answer.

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
- `ALIGNC_CACHE=off` is for measurements only: `bench.sh` and `consumers.sh` set it. With it
  two tests of `watch_build` fail.
- The runtime does not build for x86-64 on this Mac itself, because of its C
  dependencies. `linux.sh` builds and tests it in a container. Times from there say
  nothing: two copies of the same code differed by -9 to +25 %.
- A server test of the runtime which fails with status 53 has lost its port to another
  run of the tests. Run it again alone.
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
one commit. The message names the reviewed commit and has a ledger of finding and fix.

`scripts/pre-pr.sh` stops when three or more commits after the first of a branch have a
subject which begins with `fix`, unless a commit which changes a document under
`docs/impl` has the trailer `Closure-Matrix-Reopened: <axis>`. A branch with one fix
commit for each plan reaches that after three plans. Tell the owner when a branch has two:
it can still be published as it is. After that, do what the rule asks for before the
publication: name the class which the reviews keep finding, close it over the whole diff at
once, and commit that with the trailer. This batch had 33 such commits and did the second.
Its class and matrix are [above](#cells-which-every-plan-closes).

A batch is published only when the owner asks for it. In this order:

1. `scripts/db-verify-local.sh` with Docker if `apps/db` or a `pkg_db_*` test has changed.
2. A worktree of your own with a branch of its own at the last commit of all, also if that
   one changes documents only: `git worktree add -b NAME DIR HEAD`. The main worktree is
   seldom clean, because of files which are not of the loop. All steps below run in the new one.
3. A review log in the main worktree: `scripts/new-review-log.sh
   /Users/hiro/Projects/align/.git/align-review-NAME.log` writes its frame. Without a path it
   goes with the worktree. `ALIGN_REVIEW_HEAD` is the last commit which was reviewed, not the
   last one: behind it are the commits with its fixes. The text says which commits each reader
   had. Compare that with `git log`: a commit is one which a reader had, or the fix of what a
   reader found, or tests and documents which follow it. Three commits of this batch were
   none of these and were found only so. The verdict is `FINDINGS`.
   `.git/align-review-ed445368.log` is an example.
4. `scripts/pre-pr.sh --reviewer ID --review-log FILE --findings-fixed -- OWNER COMMAND`,
   in a session of its own (see [Pitfalls](#pitfalls)).
5. `git push -u origin NAME`, then `scripts/open-pr.sh --title TITLE --body-file FILE`,
   which opens a draft. `gh pr create` is not allowed.
6. For a release only: `scripts/run-suite-binaries.sh` here, and `gh workflow run nightly.yml
   --ref NAME` on x86-64, on the last commit.
7. When a check asks for a repair, commit it and go through steps 4 and 5 again, there with
   `scripts/open-pr.sh --update NUMBER` in place of a new pull request. The attestation in
   its text names the last commit, so a push without this turns it red.
8. When all checks have passed, mark it ready and merge it with a merge
   commit.

## Defects found and not fixed

They were there before the plans, or lie outside of them. Do not mix them into an
optimization. Each needs a change of its own with its own test, when the owner wants it.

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
- A module may call a C function which only another module declares, and `alignc check` takes that.
  `alignc build` takes it only if the declaring body is one for the inliner, because an interface
  holds no other declarations: otherwise it says "undefined function". In the same way it does not
  see that two modules declare one C function differently. Either the declarations belong in the
  interface, or a call needs a declaration in its own module.
- `cargo doc` with `-D warnings --document-private-items` has errors for links to
  private items.
- A function `f` with a lambda in the entry file and a module `f` with a function `lambda0` have the same name in the
  program, and the build ends in an internal error.
- `emit-obj --export` of a function which returns `i8` or `i16` does not extend the sign as C on ARM64 for macOS expects.
- `where(.field)` refuses a `slice<Struct>` as its source.
- **Calls which the checker should reject.** `draft.md` lets no argument reach what a `borrow mut` or an `out` may write. In an arena a view of an array
  which was given a name passes beside the array, also one in an option, a result or a closure. So does a column or a copy of a `soa` everywhere. The
  callee sees a view change. **`map_into` gives wrong answers then**, because its loop says `noalias`. This is older than the loop.
  `check_completed_arguments` compares what each argument owns and views after all of them have run. Arrays in an arena need a root of their own there.
- A `str` or a slice which is read out of an array and given a name counts as a view of the array: `q := ns[0].name` and then `g(ns, q)` is refused,
  where `g(ns, ns[0].name)` is not. The same goes for what is made from it in the call: `ns[0].name.trim()`, a part, `Some(ns[0].name)`, a record with it,
  the result of a function or of a block. `main` took those before plan 493. So is `g(r.a, r.v)` for a record of a `string` and a `str` which views something else. Both are safe.
- `to_soa()` of a `slice<Struct>` passes `check`, and the build ends in an internal error.
- `fill(xs)` with `fn fill(out s: slice<i64>)` and an array `xs` which is not `mut` passes `alignc check` and then fails in `alignc build`, as the first
  one of this list. Through `mut s: slice<i64> := xs` the same write is accepted by both.

## Waiting for an owner decision

- **The questions of the first survey**, in [its own table](456-survey-of-real-programs.md#for-the-owner).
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
  `float_text.rs` are therefore tested on Apple silicon only, or by hand with `linux.sh`.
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
- **Integers of mixed lengths.** Written without the class of three and four digits, and
  with a shorter calculation of eight digits, arrays whose lengths meet at four and five
  digits take 28 % less time (4.9 to 3.5 ns for each number) and times of thirteen digits
  10 % less. Arrays of three digits only take 18 % more (3.0 to 3.5 ns), of one to four in a
  fixed order 10 %. The rule for this trial was that nothing becomes slower, so it was not
  kept. Numbers of tokens or identifiers would gain. The patch is
  `trials/integers-without-the-class-of-four.patch` in the tools, the sets are
  `json-encode-random` and `json-encode-integers`.
- **One review commit for each plan.** Either smaller branches, or a rule which counts
  fix commits for each plan instead of each branch.

## Results since plan 374

The times of a row compare with the tree before it, in one session.

| Plan | What changed | Main result, Apple M1 |
| --- | --- | --- |
| 374 to 382 | Compiler: local index arrays, builder headers, small tagged values, block copies, shared producer checks, dominator tree, numbered solver | `prompt_verifier_smoke` of align-llm compiles in 65.7 s instead of 211.4 s (379) |
| 383 to 399 | Runtime and packages: HTML, XML calls, NFC, CSV, SSE, WebSocket, KV, multipart, DB rows, OpenSSL lookup, builders, arenas, JWT, S3 | in each document |
| 400 to 404 | Compiler: table hash, loop walks, parameter transport, aggregate copies, escape facts | align-llm, all units, 72.2 s before 401 and 40.5 s after 408, over several sessions |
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
| [441](441-json-text-in-one-pass.md) | The text of a JSON string is written while its end is looked for | 25 lines of code 785 to 479 ns |
| [442](442-arena-blocks-in-a-list.md) | The blocks of an arena are a list through themselves | a text of 300 bytes in an arena 61 to 44 ns, `json.doc` of a log event 117 to 62 ns |
| [443](443-shared-exits.md) | Exits share the cleanup which they have in common | a build of align-llm with 116 exits in one function 46 to 26 s, of align-pipeline 20 to 16 s with 26 % less machine code |
| [444](444-large-clears.md) | Large records are cleared as a block | a build of align-llm with ninety records of kilobytes 26 to 11 s with 34 % less machine code, its main program 9 % faster |
| [445](445-questions-asked-once.md) | Two questions of the checks are not asked again and again | `emit-llvm` of large programs 9 to 13 % fewer instructions, of one with a function of 116 exits 65 % |
| [446](446-empty-texts.md) | An empty literal is cloned without a call, and the free of null disappears | a record with mostly empty texts 41 to 48 % less |
| [447](447-short-owned-texts.md) | A short text is cloned without a call to copy it | `str.clone()` 10 to 14 % less up to 40 bytes, 31 % where lengths are mixed |
| [448](448-shared-drop-blocks.md) | Variants which own the same share one block of the drop of their sum | align-pipeline: frees -51 %, optimized IR -15 %, machine code -3 %, work of the compiler -9 % |
| [449](449-query-metadata-function.md) | The generated metadata of a query stores common fields once and returns a row in one place | align-pipeline: work of the compiler -7 %, machine code -1.3 % |
| [450](450-questions-without-a-list.md) | Questions about ownership, leaving code, paths in types and dominators build no lists | Work of the compiler: `emit-llvm` -10 to -16 %, `emit-obj` -7 % |
| [451](451-one-module-for-returns.md) | The module is not copied before its returns are rewritten | Work of the compiler: `emit-llvm` -5 to -7 %, `emit-obj` -2 to -3 % |
| [452](452-tables-shared-until-changed.md) | Copies of the states of the move and escape checks share their tables until one changes | Work of the compiler: `emit-llvm` -2 to -7 %, `emit-obj` -1 to -3 % |
| [453](453-json-fields-in-one-step.md) | A JSON field is written in one step with its name | lists of records 5 to 27 % less, texts 20 %, single records 1 to 9 % |
| [454](454-builder-writes-without-a-frame.md) | The writers of a builder keep no registers | `write_int` 16 to 19 % less, a text of 100 bytes 13 %, short ones the same |
| [455](455-short-literals-compared-in-place.md) | A text is compared with a literal of up to 16 bytes in place | 9 to 26 % less, another length or a longer literal the same; code of real programs 0.3 to 0.7 % less |
| [457](457-no-memo-in-one-build.md) | `alignc` keeps no memo unless it watches | Build of align-llm from nothing: instructions -2.2 %, peak memory 544 to 336 MB |
| [458](458-no-names-of-values.md) | LLVM keeps no names of values for objects and bitcode | The same build: instructions -1.6 %, same objects |
| [459](459-trims-in-the-arm-that-reads-them.md) | `trim` looks at eight bytes in one step, and is done only in the arm that reads it | `--index` of align-llm 12.3 % less |
| [460](460-one-look-at-64-bytes.md) | A search for one byte looks at the first 64 bytes at once | `--index` of align-llm 18 to 29 % less |
| [461](461-front-end-along-the-graph.md) | Units which do not import one another are checked at the same time | align-llm from nothing 22 % less time, align-pipeline 8 % |
| [462](462-ask-about-effects-and-types-once.md) | Effects and the parts of types are asked for only where an answer is needed | front end 9 % fewer instructions for align-llm, 14 % for align-pipeline |
| [463](463-noalias-on-shared-borrows.md) | A shared borrow of a header carries `noalias` in every body without a raw pointer | sampler 15 % fewer instructions |
| [464](464-traps-cost-the-inliner-nothing.md) | A call which ends the program costs the inliner nothing | tokenizing 5 % fewer instructions, text of tokens 3 % |
| [465](465-llvm-allocates-with-mimalloc.md) | LLVM takes its memory from the mimalloc of `alignc` | a build 2.3 % fewer instructions, cycles -1.3 % |
| [466](466-objects-by-what-they-use.md) | The identity of an object holds what the unit uses of other units, not all that they offer | a build after a new public function: align-llm 23 to 50 % shorter, align-pipeline 62 % |
| [467](467-interfaces-as-far-as-named.md) | A unit is checked against the items of the interfaces which it names, directly or through others | a build after a new public function: align-llm 14 to 88 % shorter, align-pipeline 41 %; after a new public type 58 to 93 % and 85 % |
| [469](469-puts-in-the-program.md) | `put_*` writes into free room without a call, and a loop which only puts keeps the position in registers | 4,000 puts 8.5 to 11 cycles each to 1.3 to 2.4; align-media up to 72 % fewer cycles, WAV of align-voice 37 % |
| [470](470-pushes-in-the-program.md) | Every element is pushed into free room without a call, also records, texts and builders of an arena, and a loop keeps the position in registers | 4,000 records 15 to 4.2 cycles each, in an arena 19 to 2.8, numbers under a condition 5.8 to 2.3 |
| [471](471-json-reads-the-record-in-place.md) | `json.encode` reads a record where it is, without a copy | a build of align-llm 14 % fewer instructions, machine code -2.6 %, encoding the same |
| [472](472-lengths-of-views.md) | LLVM knows that a length is below `2^62`, also of a view passed by value, which is a pointer and a length now | reads of four bytes in a loop 1.6 to 1.8 cycles each to 0.12, as C and Rust; guides of align-media 14.5 % fewer instructions |
| [473](473-any-and-all-stop-early.md) | `any` and `all` stop early where nobody can tell, in blocks of constant length | an early hit in 4,000 elements as C and Rust, 17 to 900 times faster than before; 16 numbers of eight bytes 0.62 of the time |
| [474](474-integers-sorted-by-the-runtime.md) | The runtime sorts whole numbers and `char`: compared, counted or moved byte by byte | 100,000 `i64` 92 to 14 cycles each, `u8` 90 to 2.5, as Rust or faster |
| [475](475-lists-of-characters-in-pipelines.md) | A loop which could have vectors calls a form of a function which computes both sides of `&&` and `\|\|` and both arms of an `if`; others keep the branches | lists of characters and short ranges 2 to 14 times faster, faster than C and Rust, also before `reduce`; machine code of the real programs unchanged |
| [476](476-texts-sorted-by-the-runtime.md) | The runtime sorts texts by eight bytes at a time, as numbers | 1,000 words 366 to 39 cycles each, 100,000 from 676 to 91, a quarter of Rust; machine code of one sort 2,364 to 228 bytes |
| [477](477-where-before-other-stages.md) | What stands behind a `where` is computed for every element and left out by a `select`, also before `min` and `max` of floats | `where(…).max()` of `f64` 4.0 to 0.39 cycles, `f32` to 0.20, with a `map` of `i32` 3.0 to 0.26, a tenth of C and Rust; two `where` over a `soa` 2.6 to 0.9 |
| [478](478-elements-sorted-by-keys.md) | The runtime sorts floats, and elements by keys: a key and the place of its element are one number, and each element moves once | 1,000 records by a number 80 to 17 cycles each, half of Rust, by a text 376 to 54, a seventh; 1,000 `f64` 94 to 27; machine code of one sort 2,936 to 420 bytes |
| [479](479-first-bytes-and-ends-of-texts.md) | `<` of texts looks at the first bytes in the program, `trim` at both ends; the runtime compares up to 32 bytes by words | `<` over words 6 ns to 1, a third of Rust; `trim` 13 cycles to 2; `sort_by(a < b)` over words a half to a quarter; align-llm 0.3 % larger |
| [480](480-lanes-of-counts-and-sums.md) | `count`, and sums of small numbers as large ones, are added up in lanes as wide as the elements, 64 elements at a time | 4,000 bytes counted in 0.04 cycles each instead of 0.49, a twelfth of C and Rust; `(x as i64) * 3 - 7` of `i8` 0.91 to 0.045; `x as i64` 0.19 to 0.04 |
| [481](481-loops-which-subtract.md) | **A wrong result:** LLVM 22 unrolls a small loop which subtracts from a total wrongly, for processors of Apple. The option which does that is off, for programs and for the runtime | `total = total - xs[i]` beside a value which depends on the one before gave -69 in place of -2,609, on macOS since the change to LLVM 22. No program became slower |
| [482](482-sort-by-without-merges.md) | `sort_by` with a comparator whose calls nobody can tell: `a > b` is sorted by the runtime, all others by pivots without branches | 100,000 `i64` 92 to 15 cycles each, records 104 to 27, by two keys 116 to 43; 1.7 to 6 times slower than Rust before, 0.8 to 1.5 now; ordered input 3 to 9 times faster; machine code of one sort 1.3 to 3.4 KB |
| [483](483-short-texts-in-the-program.md) | `write_char` and literals of up to 32 bytes in the program, also those of templates and `json.encode`; the writers of the runtime get the length and return it; no batches of writes any more | Characters 7.5 to 1.3 cycles, rows of names and numbers 52 to 22, words with a separator 24 to 13, `template` 98 to 78; all but pieces of one to three bytes faster than Rust; machine code of align-llm +2.7 %, its build 1.7 % more instructions |
| [484](484-filtered-arrays-without-branches.md) | `to_array`, `sort`, `par_map` and `scan` behind a `where`, and `partition`, write every element, and only the end asks whether it stays | Half of new random numbers kept: 9 to 13 cycles for each element to 1, `partition` 10 to 1.3, records 9 to 1.2 to 4.6, a sixth of C and Rust; 1 to 4 cycles slower where hardly anything is kept; machine code of these loops a quarter smaller |
| [485](485-loops-which-append-unrolled.md) | A short loop which writes a number and moves the end of an array by a condition does four elements in each round, unless the program is to be small | `where` with `map` and `to_array` 2.05 to 1.15 cycles for each element, 160 to 250 bytes more for such a loop |
| [486](486-par-map-by-its-time.md) | `par_map` measures its first elements, and shares the others if they take 50 µs or more; behind a `where` it runs each element once; every integer sum behind it needs no array | 4,000 elements of 42 ns 167 to 61 µs, eight of 0.3 s 2.4 to 0.66 s, a million short ones behind a `where` 1.6 to 1.1 ms; short inputs as before |
| [487](487-kernels-are-functions.md) | The part of a `par_map` which a thread runs is a function of the program, made by the lowering of all pipelines | `where` and `x * 3 + 1` 10 to 1.4 cycles for each element, as one thread; 1,000,000 elements 1.07 to 0.30 ms, one thread 0.79; the compiler has 3,000 lines less |
| [488](488-search-without-preparation.md) | `contains` and `find` look at all 64 places of a text at once, short ones with two aligned loads, longer ones step by step; the compiler prepares no searcher any more | Words 31 to 14 cycles, lines 61 to 20, 65 to 128 bytes 192 to 29, less than half of Rust; behind a `where` 27 to 14 and 34 to 20; 900 lines less |
| [489](489-one-check-for-a-nest.md) | One test in front of a loop, or of a nest of loops, asks for every place in it, also for clamped ones; what can never be wrong is not checked | A blur 17.7 to 8.8 cycles for each element, a matrix by a vector 2.1 to 1.1, as C; align-media 2 to 16 %, the sampler of align-llm 11 % fewer cycles; its build 1.8 % more instructions |
| [490](490-llvm-23.md) | LLVM 23 in place of 22, as the minimum toolchain; what worked around 22 is gone | A sum of vectors 0.65 to 0.17 cycles for each number; 651 small programs and the real ones the same together; align-llm built in a quarter less time |
| [491](491-one-table-for-texts.md) | One table numbers texts for `group_by`, `agg` and `dict_encode`; short ones are in the table themselves, and the search needs no branch on which one it is | Four texts of 8 bytes in random order: `sum` 39 to 11 cycles for each row, `agg` 29 to 20, `dict_encode` 17 to 10; 50,000 texts a third less; above 96 bytes up to 20 % slower, 1.6 times if all are different |
| [492](492-constant-arrays-of-every-length.md) | Constant arrays of every length are read in place, no longer from 32 elements on | Two reads of 16 numbers of eight bytes 1.9 to 0.7 ns; a pipeline over 20 elements 4.3 to 3.5 |
| [493](493-noalias-on-parameters.md) | The header of a `borrow mut` carries `noalias`. The checker rejects an owner which moves in beside its view | Loops which write through a `borrow mut` array 1.5 to 0.5 and 1.2 to 0.56 cycles. Elements had it at first, which was wrong |
| [494](494-arena-storage-without-zeros.md) | Arena storage is no longer filled with zeros before generated code writes it | Arrays in an arena 34 to 21 cycles for each element, `to_soa` 4.4 to 2.6, C 2.7 |
| [495](495-records-copied-as-a-whole.md) | A small record with many fields is copied as bytes, not field by field | Filtered records of 11 fields 3.3 to 2.2 cycles, as C |
| [496](496-short-appends-to-buffers.md) | `buffer.append` and a buffered `writer.write` copy short pieces without a call | 38 to 10 cycles and 5.0 to 3.3 ns for each. align-llm tokens to text 3.5 %, tokenizing 1.5 % fewer instructions |
| [497](497-filtered-bytes-in-blocks.md) | `where` which makes an array of bytes asks for 64 elements in vectors, and the runtime moves the kept ones together | 1.0 to 0.43 cycles for a byte (Rust 2.8), one of five characters 1.3 to 0.54 |
| [498](498-views-apart-in-nests.md) | A nest which gets a copy without checks also asks whether its views are apart, and LLVM knows it in the copy | Sums of the rows of a matrix 0.46 to 0.26 cycles, a blur 8.8 to 7.8. Real programs the same |
| [499](499-parts-of-texts-compared-in-place.md) | `starts_with` and `ends_with` of a literal of up to 16 bytes are compared in the program, as `==` | 2.24 to 1.30 cycles for each text, Rust 1.64. Real programs the same |
| [501](501-a-text-and-its-own-trim.md) | `s == s.trim()` looks at the ends of the text, and the trims of the runtime at one word | `--index` of align-llm 22 % fewer instructions, 9 % fewer cycles |
| [502](502-searches-ahead-of-a-loop.md) | A loop over the lines of a text finds the ends of the next lines ahead, in blocks of 64 bytes | `--index` of align-llm 27 % fewer cycles. Lines of a long text 0.53 to 0.37 cycles for each byte, of 100 bytes 0.62 to 0.81 |
| [503](503-buffer-headers-in-the-frame.md) | The header of a buffer which stays in its function is in the frame | 40 to 60 cycles for each buffer: 16 puts of `f32` 7.3 to 4.8 cycles each. Real programs as before |
| [504](504-parts-of-a-known-length.md) | A part `x[at..at + 3]` is written behind a buffer or builder by the program | 1.8 to 3.9 times faster, hexadecimal digits 10.0 to 2.7 cycles/byte. Real programs as before |
| [505](505-random-numbers-in-the-program.md) | `r.next()` is written where it is called | 10.4 to 4.2 cycles each; the noise of align-media takes 18 % fewer cycles |
| [506](506-the-clock-and-short-digests.md) | `time.instant` reads one number; a thread keeps its context for digests | 25 to 11 ns, and 140 to 79 ns for 32 bytes. Real programs as before |
| [507](507-crc32.md) | `compress.crc32`, and hashes in `par_map` | A PNG without compression takes a tenth of the cycles, once align-media calls it |
