# Survey of real programs and candidates in order

The first survey of the [optimization loop](optimization-loop-handoff.md#how-the-loop-goes) in its form of
2026-12-31. **The order of what counts has changed since**, see [there](optimization-loop-handoff.md#what-counts), and
the list here is done. The first part is the baseline which every later measurement is compared with. The second part is
the list which the trials work through from the top.

## Baseline

2026-12-31, Apple M1 (four fast and four slow cores), macOS 27.2, `release`, compiler and runtime of `e7389843`,
which is plan 455 and all before. Sources: align-llm `da833e38`, align-pipeline `0319561`, model
`Qwen3.5-0.8B-Q4_0.gguf`. `apps.py` of the [tools](optimization-loop-handoff.md#measure) makes the inputs,
builds the programs and measures them:

```bash
python3 $T/apps.py build VERSION                 # both programs with target/release of the tree
python3 $T/apps.py run 3 c455 VERSION            # each workload three times in turn, best, 1 minute
python3 $T/apps.py builds 2 c455 VERSION         # from nothing, unchanged, one body changed, 2 minutes
python3 $T/apps.py profile VERSION WORKLOAD
```

### Runs

| Workload | Wall ms | CPU ms | Where the CPU time goes |
| --- | ---: | ---: | --- |
| `align-llm --index` of its own repository, 2,111 files | 4,997 | 4,752 | `str.find` 48 %, `trim`, `trim_start`, `trim_end` 25 %, code of the program 14 %, opening and reading files 11 % |
| `--tokenize`, 1 MB of source | 247 | 244 | three generated functions 78 %, `malloc` and `free` 14 % |
| `--tokenize`, 1 MB of Japanese | 311 | 307 | the same three 80 %, `malloc` and `free` 12 % |
| `--detokenize`, 200 KB | 134 | 130 | loading the vocabulary: generated functions about half, start and digests of OpenSSL, copies |
| Sampler, 152,000 entries for each token, 55 times | 24 | 19 | one generated loop, 0.24 ms for a token; the rest is the start of the process |
| `--select-tests` | 99 | 64 | `git` processes |
| `--inspect-gguf`, `--model-ir`, `--version` | 11, 12, 6 | 10, 10, 5 | start of the process and its libraries, about 5 ms |
| align-pipeline as a server, 1,000 times the whole state | 1,931 | 1,080 | SQLite and the system calls which open its files for each request, over 80 % |
| 3,000 times "not modified" | 760 | 240 | system calls of one connection for each request |
| 400 changes of a scene | 1,692 | 690 | SQLite, writing to disk, sending the state; checking UTF-8 5 %, reading JSON 3 % |
| 1.6 GB of a download | 663 | 510 | `read` and `writev` |

The times of this computer vary with its state. The same version `c455` took 11.7 s and CPU 43 s for align-llm from
nothing, and 1,067 ms for the states of the server, some hours after these tables. So a later version is compared
with `c455` in the same run, in turn, and never with the numbers here. Shares and instructions hold.

A server works on requests of one client after the other here. Its waiting is not in the CPU time.

### Builds

| Program | From nothing | One body changed | Nothing changed |
| --- | --- | --- | --- |
| align-llm, 213 units | 16.8 s, CPU 58.2 s | 2.0 s, CPU 2.1 s | 0.9 s, CPU 0.9 s |
| align-pipeline | 5.9 s, CPU 21.0 s | 0.8 s, CPU 1.2 s | 0.7 s, CPU 0.8 s |

From nothing, the main thread reads, checks and lowers one unit after the other and is busy for about 90 % of the
time, while the seven threads of the code generator are busy for 57 % of theirs. Of the CPU time the passes of LLVM
take 39 % (the inliner and what runs with it 21 %), writing machine code 31 % (choosing instructions 10 %, their order
5 %, registers 3 %), making the IR 10 %, and the front end 19 % (checks 8.5 %, MIR 8 %). When nothing has changed,
two thirds of the time are the linker of the system, which runs again.

### Changes since the baseline

Measured again after every five trials.

| Date | Plans | `c455` and the new version in turn |
| --- | --- | --- |
| 2026-12-31 | 457 to 461 | `--index` 4,650 to 3,017 ms (-35 %). Tokenizing, text of tokens, sampler and selection of tests within 2 %. The server within 3 %, its spread. align-llm from nothing 11.4 to 8.7 s (-23 %), with 661 to 576 MB; align-pipeline 4.1 to 3.6 s (-12 %), with 439 to 376 MB, both without the link, which the older compiler refuses once the source of the runtime has changed |
| 2026-12-31 | 457 to 465 | `--index` 4,510 to 2,953 ms (-35 %). Sampler 16.0 to 14.7 ms (-10 %). Tokenizing -3 % (instructions -5 %). Text of tokens +0.7 % of time, -3.3 % of instructions. Small commands and the server within 3 %, their spread. align-llm from nothing 12.0 to 8.8 s (-27 %), with 669 to 580 MB; align-pipeline 4.4 to 3.6 s (-17 %), with 446 to 372 MB, both without the link. Of this, plans 462 to 465 gave 1 % and 8 % |

## Candidates in order

The order is effect on real programs, times how sure it is, divided by work. "Measured" is a ceiling which was
measured on 2026-12-31. All other gains are estimates of a reading and have to pass their ceiling first. After each
trial the row gets its result, and the order is looked at again.

| | Candidate | Where it acts, share | Expected gain | Work, danger | Ceiling |
| ---: | --- | --- | --- | --- | --- |
| 1 | [No memo in one build of the command line](#1-no-memo-in-one-build-of-the-command-line) | Every build | **Kept**, [plan 457](457-no-memo-in-one-build.md): 2.2 % of all instructions, peak memory 544 to 336 MB | | |
| 2 | [Trims in place and only where needed](#2-trims-in-place-and-only-where-needed) | 25 % of `--index` | **Kept**, [plan 459](459-trims-in-the-arm-that-reads-them.md): 12.3 % of `--index` | | |
| 3 | [No names of values in LLVM](#3-no-names-of-values-in-llvm) | Every build | **Kept**, [plan 458](458-no-names-of-values.md): 1.6 % of all instructions, same objects | | |
| 4 | [One look at 64 bytes in a search for one byte](#4-one-look-at-64-bytes-in-a-search-for-one-byte) | 48 % of `--index` | **Kept**, [plan 460](460-one-look-at-64-bytes.md): 18 to 29 % of `--index` | | |
| 5 | [The front end along the graph of units](#5-the-front-end-along-the-graph-of-units) | 90 % of the time of a build from nothing | **Kept**, [plan 461](461-front-end-along-the-graph.md): align-llm 22 % less time, align-pipeline 8 % | | |
| 6 | [One answer for one question about a type](#6-one-answer-for-one-question-about-a-type) | About 14 % of the main thread | **Kept**, [plan 462](462-ask-about-effects-and-types-once.md): 9 and 14 % fewer instructions of the front end | | |
| 7 | [Facts of headers for each parameter](#7-facts-of-headers-for-each-parameter) | Sampler, tokenizer | **Kept**, [plan 463](463-noalias-on-shared-borrows.md): sampler 15 % fewer instructions, tokenizer nothing | | |
| 8 | [Traps cost the inliner nothing](#8-traps-cost-the-inliner-nothing) | 13 % of tokenizing | **Kept**, [plan 464](464-traps-cost-the-inliner-nothing.md): tokenizing 5 % fewer instructions, text of tokens 3 % | | |
| 9 | [A build after one changed body](#9-a-build-after-one-changed-body) | 2.0 s, half of it above an unchanged build | **Not built**: 7 % at most, and only with an answer of the owner about the replay | | |
| 10 | [Short arrays of unknown length in the frame](#10-short-arrays-of-unknown-length-in-the-frame) | `malloc` and `free`, 12 to 14 % of tokenizing | **Open again**: mimalloc is refused, so it goes into the list of the next survey as an ordinary candidate | | |
| 11 | [Allocations of LLVM through mimalloc](#11-allocations-of-llvm-through-mimalloc) | 5.6 % of the code generator | **Kept**, [plan 465](465-llvm-allocates-with-mimalloc.md): a build 2.3 % fewer instructions, cycles -1.3 % | | |
| 12 | [The block of the last search kept](#12-the-block-of-the-last-search-kept) | 26 % of `--index` after plan 460 | **Not built**: 2.8 % of the cycles of `--index` at most, in a form which is not sound, with 4.5 % more instructions | | |
| 13 | [Keys of objects without interfaces](#13-keys-of-objects-without-interfaces) | Builds after a changed interface | **Kept**, [plan 466](466-objects-by-what-they-use.md): a build after a new public function 23 to 62 % shorter | | |
| 14 | [One verification less](#14-one-verification-less) | Every build | **Not built**: 0.5 % at most, and a broken module would no longer be told from a broken merge | | |
| 15 | [Conditions of scalars without branches](#15-conditions-of-scalars-without-branches) | 23 % of tokenizing | **Not built**: 3 % more to 5 % less in a copy of the source, no sure gain | | |
| 16 | [Interfaces as far as a unit names them](#16-interfaces-as-far-as-a-unit-names-them) | Builds after a changed interface | **Kept**, [plan 467](467-interfaces-as-far-as-named.md): a build after a new public function 14 to 88 % shorter, after a new public type 58 to 93 % | | |

### 1. No memo in one build of the command line

`align_driver::memo` keeps lowerings and objects for a process which compiles the same thing again. `alignc build`
never does, but it writes the whole checked HIR of every unit as hexadecimal text for the key, writes the MIR once
more for the key of the object, and keeps copies. [Plan 10](10-cache-first-optimization.md) measured under 0.5 % with
a debug compiler and eight modules, before the key had its present form. Found in the profile; no outside source.
Keep it for `--watch`, the tests and the library.

### 2. Trims in place and only where needed

`align_rt_str_trim`, `_start` and `_end` are calls which step through bytes. Go does
[the same with a table](https://github.com/golang/go/blob/64a77d9b6a53d426970e6464bff714a3fa65ab1b/src/strings/strings.go#L1093-L1120).
Three parts, each measured alone:

- The test of the first or last byte stands in the program, and only white space calls.
- Eight bytes are looked at in one step, as `path_trim_slashes` does. 95 % of the lines of align-llm begin with at
  most six spaces.
- `trimmed := line.trim()` stands before a condition which most lines fail. LLVM has a pass which
  [moves such a call into the branch](https://github.com/llvm/llvm-project/blob/ca7933e47d3a3451d81e72ac174dcb5aa28b59d1/llvm/lib/Transforms/Scalar/Sink.cpp#L103-L253),
  but `default<O2>` does not run it. A pass of our own order is an [owner decision](#for-the-owner); moving the call in
  MIR is not, and plan 459 does that. In `opt` it moved in `has_public_symbol`.

### 3. No names of values in LLVM

rustc [drops the names](https://github.com/rust-lang/rust/blob/ded5c06cf21d2b93bffd5d884aa6e96934ee4234/compiler/rustc_codegen_llvm/src/lib.rs#L389-L434)
of values unless [somebody will read the IR](https://github.com/rust-lang/rust/blob/ded5c06cf21d2b93bffd5d884aa6e96934ee4234/compiler/rustc_session/src/session.rs#L674-L684).
Align kept them for objects too. Names of functions and globals are not concerned. `emit-llvm` keeps all.

### 4. One look at 64 bytes in a search for one byte

memchr, which Align calls, tests
[sixteen bytes, then aligned blocks, each with its own branch](https://github.com/BurntSushi/memchr/blob/9a179612d1a534ccd33546b9b21b44cc4ab3dfa6/src/arch/generic/memchr.rs#L143-L215).
Ends of lines fall into all of these, so nearly every call has a branch which cannot be foreseen. simdjson makes
[one mask of 64 bytes](https://github.com/simdjson/simdjson/blob/7ed5fb439a3063ffeb4678fffde2439c19d32944/include/simdjson/arm64/simd.h#L494-L512).
Replayed over the input, `--index` searches 166 million times for the end of a line, 42 bytes away on average.
The rejected trial after plan 442 was a loop with seven vector operations for a block. This is one look with one
branch. The sketch (`trials/find-byte-64-first-sketch.patch` in the tools) made searches in texts under 64 bytes slower, so
those need their present path without a detour. Set `short-search`.

### 5. The front end along the graph of units

`walk_inner` reads, checks and lowers all units on one thread while the seven of the code generator wait 43 % of their
time. A unit needs only the interfaces of its imports. Cargo starts what
[the most other work waits for](https://github.com/rust-lang/cargo/blob/344c4567c634a25837e3c3476aac08af84cf9203/src/cargo/util/dependency_queue.rs#L101-L161),
and rustc and Go take [large](https://github.com/rust-lang/rust/blob/ded5c06cf21d2b93bffd5d884aa6e96934ee4234/compiler/rustc_codegen_ssa/src/back/write.rs#L1637-L1650)
[pieces first](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/compile/internal/gc/compile.go#L134-L142).
By size of source the longest chain is 22 % of align-llm and 73 % of align-pipeline, whose `pkg.db` is one chain.
Larger pieces first without the parallel front end gain nothing. Before the first line: an audit of shared state, since
[plan 10](10-cache-first-optimization.md) says that the checker was never audited for it, and a closure matrix for the
order of diagnostics, numbers of files, descriptors and publication.

### 6. One answer for one question about a type

`solve_fn_type_effects`, `fn_effect_leaf_paths` and `storage_type_paths` walk the same types again for each question.
rustc keeps [such properties as flags](https://github.com/rust-lang/rust/blob/ded5c06cf21d2b93bffd5d884aa6e96934ee4234/compiler/rustc_type_ir/src/flags.rs)
of the type. Plan 450 skipped types without parts. The replay must not read answers of the checker.

### 7. Facts of headers for each parameter

`view_facts_plan` drops all facts of a function if one statement is not on its list. rustc states
[size, `noalias` and `readonly` by the type alone](https://github.com/rust-lang/rust/blob/f8297e351a40c1439a467bbbb6879088047f50b3/compiler/rustc_ty_utils/src/abi.rs#L316-L360).
With the attributes the loop of the sampler has 18 instructions instead of 22 and no bounds check. A wrong `noalias`
is a wrong program, so plan 69 is opened again with its matrix first.

### 8. Traps cost the inliner nothing

Each bounds check adds the cost of a call to its function. LLVM reads
[`call-inline-cost`](https://github.com/llvm/llvm-project/blob/ca7933e47d3a3451d81e72ac174dcb5aa28b59d1/llvm/lib/Analysis/InlineCost.cpp#L703-L717)
at such calls, and Go [counts no panics](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/compile/internal/inline/inl.go#L55).
With zero, `heap_swap` and `scalar_code` go into their callers for 0.5 % more code in the tokenizer.

### 9. A build after one changed body

Taken after plan 464. `tokenizer_qwen2.align` of align-llm changes, the compiler alone takes 1.16 s, and 0.31 s if
nothing changed:

| Part | Time |
| --- | ---: |
| LLVM: passes 266, machine code 218, the rest 50 | 534 ms |
| Check and lowering of the unit, of which the replay is 84 | 136 ms |
| Link | 109 ms |
| Everything else | 40 ms |

All of it runs one after the other. Two ways were calculated and not built:

- The replay on a thread of its own. An object could begin 84 ms earlier (7 %) if LLVM takes MIR whose HIR is not yet
  confirmed. That is a part of the question to the owner about the replay at the MIR boundary. A build from nothing gains
  nothing for align-llm: after plan 461 its front end is no longer the longest way, all cores are busy until the end.
- Machine code of one unit on two threads. Splitting the optimized module costs a copy for each part, so of 218 ms about
  80 are gained (7 %), and the objects are others than today.

### 10. Short arrays of unknown length in the frame

`bpe_piece_append` makes nine arrays for each piece of four bytes or more. Go puts a `make` which does not escape
[into the frame if it is short](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/compile/internal/walk/builtin.go#L569-L622),
tested when it runs. The arrays come from a helper here, so the storage has to be passed to it.
After plan 464 `malloc` and `free` are about 9 % of the program without its start, in 425 samples. A faster allocator
gained 7 %, and an array in the frame can hardly gain more. This needs another way to return an array. The owner
decided against the allocator on 2026-12-31, so this is a candidate again.

### 11. Allocations of LLVM through mimalloc

`alignc` uses mimalloc for Rust alone. rustc [replaces `malloc` itself](https://github.com/rust-lang/rust/blob/ded5c06cf21d2b93bffd5d884aa6e96934ee4234/compiler/rustc/src/main.rs#L6-L75).
A program with mimalloc 3 interposed did not start on macOS 27, so look at that first.

### 12. The block of the last search kept

memchr [begins again after each match](https://github.com/BurntSushi/memchr/blob/9ba486e4ba7e865c0510305c5dacba73988d9f31/src/arch/generic/memchr.rs#L1044-L1060).
Plan 409 keeps the mask for `split` and halved it. For loops with `find` one reading expected 15 to 20 % of `--index`
before plan 460, which halved the share of these searches. The other expected nothing, because two lines of three need
a new block.

**Measured on 2026-12-31**: the runtime kept the address and the marks of the last block with an end of a line in two
globals, for one thread, and believed them also after a write. `--index` took 4.5 % more instructions and 2.5 to 2.8 %
fewer cycles, in two runs of seven and nine. A sound form also has to know that nobody wrote to the text, which costs
more. Not built.

### 13. Keys of objects without interfaces

The key of an object holds the hashes of all interfaces below, though the object depends on the MIR alone. Go keys
[by the content of the inputs](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/go/internal/work/exec.go#L1352-L1392).
Plan 10 made the present key on purpose, so look for inputs which the MIR does not show.

### 14. One verification less

`return_transport.cpp` verifies twice, and the merged module is verified again. Only the first of the two has a
reader before the next. clang and rustc verify [only when asked](https://github.com/llvm/llvm-project/blob/4434dabb69916856b824f68a64b029c67175e532/clang/lib/CodeGen/BackendUtil.cpp#L1000-L1001);
that is not proposed.

### 15. Conditions of scalars without branches

`lower_short_circuit` always branches, and LLVM
[does not undo it](https://github.com/llvm/llvm-project/blob/ca7933e47d3a3451d81e72ac174dcb5aa28b59d1/llvm/lib/Transforms/Utils/SimplifyCFG.cpp#L3844-L3857).
The heap of Rust [chooses the child without one](https://github.com/rust-lang/rust/blob/f8297e351a40c1439a467bbbb6879088047f50b3/library/alloc/src/collections/binary_heap/mod.rs#L790).
Go avoids it where [the result is an address](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/compile/internal/ssa/branchelim.go#L75-L86),
as here, and plans 432 and 440 rejected similar forms.

### 16. Interfaces as far as a unit names them

Found by plan 466. After it a public function more compiles one object, but every unit above is checked again, and a
public type more still compiles all of them, because it moves the numbers of the types. Giving the types other numbers
at the end of the lowering is dangerous: a number which is forgotten means another type, and no error.

Instead a unit would read only those items of an interface whose names stand in its source, and what these name in
turn. A name which is missing is then an error of the checker. The front end of a unit whose part is unchanged is found
in the cache. Go [reads the export data of an object when it is first
named](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/compile/internal/importer/ureader.go).
The interfaces cost little when a program is built from nothing: imported bodies are 0.7 % of the MIR.

### Looked at and not listed

The move checker walks functions again whose callees changed their facts: 154 of 6,848 walks and 0.33 of 7.2 s of the
front end of align-llm. Callees first would save less than 1 % of a build.

## For the owner

| Question | What it would bring | Why it needs a decision |
| --- | --- | --- |
| No link when nothing has changed | An unchanged build of align-pipeline from 0.7 to about 0.2 s, of align-llm from 0.9 to about 0.3 s | [Plan 21](21-build-perf-plan.md) says that a hit never suppresses the final link. Go [compares an identity in the output](https://github.com/golang/go/blob/6e676ab2b809d46623acb5988248d95d1eb7939c/src/cmd/go/internal/work/buildid.go#L464-L511). A changed library of the system which the key misses would leave an old program |
| mimalloc in the runtime | Measured: tokenizing 7 % less, reading a vocabulary 7 % less, full states of the server 7 % more CPU, program 113 KB larger | **Refused on 2026-12-31**: a program may be linked with a C library which brings its own mimalloc, and two of them in one process can corrupt memory. Fewer allocations instead |
| A pass order of our own, here `sink` after `default<O2>` | Measured: 2 % of `--index` more than plan 459 brings, nothing elsewhere | The settled decision is the stock pipeline |
| Files sent by the kernel (`sendfile`) | A download 25 to 40 % less CPU, unsure | A new operation of a stream. nginx [does it on macOS](https://github.com/nginx/nginx/blob/bf52e2adfa3120b2fcc7dea2fdddd851103249f1/src/os/unix/ngx_darwin_sendfile_chain.c#L13-L28) |
| A cache of prepared statements as a connect option | About 10 of 80 µs for a "not modified", a guess | A new public option, as in [rusqlite](https://github.com/rusqlite/rusqlite/blob/83673365bc753fd1228024c936ce22ada029aca5/src/cache.rs) |

## Seen in the consumers

Nothing here is changed by this work. It is for the owner to pass on.

- `is_imported_qualifier` in `repo_index.align` of align-llm reads the whole file again for nearly every `x.y`: 122 of
  166 million lines. Collecting the imports once for a file would take about half of the time of `--index` away, more
  than candidates 2 and 4 together, and would halve their gain.
- `store.open` in align-pipeline opens SQLite, sets it up and creates its tables for each request. A connection which
  is kept, for which `pkg.db.pool` exists, would remove most of the CPU time of a full state.
- `pair_hash` in the tokenizer does seventeen multiplications in a chain, about 68 cycles for each lookup, and lookups
  are about half of tokenizing.

## Looked at and left

| Idea | Why |
| --- | --- |
| A link with mold or LLD on macOS | The link is 0.7 % of a build from nothing |
| No SLP vectorizer, a lighter inliner, lower levels | Plan 21: the output is always fully optimized |
| Parsing in parallel | Three samples in the profile |
| Several checkers for one graph, as typescript-go | Each repeats the caches of the others. Units are the boundary here |
| One mask for several searches in one text | 5 % of the searches of `--index` |
| StringZilla's search | The same first branch at sixteen bytes |
| `read_file` without its last `read`, fewer socket options | 0.1 % of `--index`, about 3 of 80 µs |
| A cache of size classes of our own | `align_rt_free` gets no size, so each block would need a header |
| TBAA in more functions | Nothing beyond `noalias` in the tokenizer and the sampler |
| Waking of the pool, more of JSON and text building | No workload of the baseline spends 3 % there |
| The leads of plans 441 to 454 | 2 % or less of any workload here: columns of `pkg.csv`, floats and short fields of records, keys in `json.scan`, `f32`, waits of task groups, the cleanup of a `break`. Take one up if a program shows it |

Not read in this survey: Swift, Codon, ty, sccache, the query system of rustc, the incremental compiler of Zig,
`prove.go` of Go, simdutf, yyjson, sonic-rs, and x86-64 and Linux anywhere.
