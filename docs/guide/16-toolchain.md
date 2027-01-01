# The toolchain: alignc, align-repl, the formatter, the lints

> 🌐 **English** · [Japanese](./ja/16-toolchain.md)

One binary, `alignc`, carries the compiler, runner, formatter, cache controls, and inspection tools; a second, `align-repl`, drives the same compiler as an interactive session. A multi-file program starts at one entry file; imports form the build graph, so there is still no separate build-file dialect.

## The commands you'll actually use

```text
alignc check file.align         # whole-program parse + typecheck + lints
alignc run   file.align [args…] # build + execute; trailing args → main(args)
alignc test  file.align         # run tests in the explicit entry/import closure
alignc build file.align         # executable named <stem> in the current directory
alignc fmt   file.align --write # normalize formatting in place
```

The edit loop is `check` and `run`. Multi-file builds compile one module per `.align` file, check imports against explicit interfaces, and link the reachable DAG. `check-per-unit` exposes that interface-based checker; `emit-interface` prints each unit's public surface and interface/implementation hashes.

## What a clean check proves

`check` analyzes the entry file and its reachable imports together. `check-per-unit`
uses the same interface-based frontend walk as `build`, including checked-HIR
validation, MIR lowering, and producer certification, but emits no executable.
The commands cover these diagnostic classes:

| Diagnostic class | `check` | `check-per-unit` | `build` |
|---|---|---|---|
| Source loading, syntax, names, types, lints, moves, borrows, regions, and effects | Whole-program analysis | Per-unit analysis | Per-unit analysis |
| Imported interface contracts and consumer generic instantiation, including reconstructed borrow, region, mutable-retention, and cleanup facts | No separate interface boundary | Checked | Checked |
| Checked-HIR validation, MIR lowering and producer certification, and interface descriptor formation | Deferred | Checked | Checked |
| Emission-time callable/callback and parallel-kernel ABI validation, native layout, LLVM verification, optimization, and object emission | Deferred | Deferred | Checked when emitting code |
| Build-only options and inputs, runtime/PGO artifacts, native libraries and symbol resolution, linking, and executable publication | Deferred | Deferred | Checked when applicable |

Whole-program and per-unit analysis need not produce identical diagnostics: the
latter checks calls against published module contracts. In particular, a clean
`check` does not establish that the interface-based borrow/region analysis or
MIR certification will accept the program. `check-per-unit` covers those phases;
it does not cover the two native-build rows above. Build caches can reuse validated
frontend results or object bytes instead of repeating those phases.

For a compiling checkpoint, use the same entry file and dependency sources for
both commands, and build with the intended target/profile/linker options:

```text
alignc check-per-unit path/to/main.align
alignc build path/to/main.align
```

A clean check is not a promise that native code generation or linking succeeds.
An internal checked-HIR/MIR or backend validation failure on a legal program is
still a compiler defect to report; these phase boundaries do not add language
restrictions or excuse inconsistent ownership checking.

## Build caches

Two content-addressed caches sit behind every build, both default-on and both silent unless asked. Codegen also runs parallel workers:

```text
alignc build app.align --cache-stats -j 4
alignc cache clear
```

`--cache-stats` reports the two layers in pipeline order — the frontend first, then codegen:

```text
alignc: cache: main frontend hit
alignc: cache: 1 frontend: 1 hit, 0 miss
alignc: cache: main hit
alignc: cache: 1 unit(s): 1 hit, 0 miss
```

The **frontend cache** stores each unit's checked interface summary, its diagnostics, and its link libraries, so a later process does not re-check that unit. Its identity is frontend-only: the unit's exact source bytes, the transitive interface closure it was checked against, the compiler and interface-format identity, and the resolved target triple — which on an Apple target carries the deployment target, and never the kernel version. Profile, `--target-cpu`, runtime LTO, and PGO mode are deliberately absent, because none of them changes what the frontend produces — one entry serves every build configuration.

The **codegen cache** stores object bytes, so its identity does include those backend knobs: profile, target CPU, exports, runtime bitcode, LLVM identity, and PGO mode. Rebuilding the same source under a different `--profile` or `--target-cpu` therefore hits the frontend and misses codegen, and `--cache-stats` names the reason:

```text
alignc: cache: main frontend hit
alignc: cache: main miss (profile)
```

A hit in either layer means reusable bytes, not merely a newer timestamp. `-j` overrides `ALIGNC_JOBS`. `ALIGNC_CACHE=off` disables both layers and `ALIGNC_CACHE=<path>` relocates them; the two live in disjoint subtrees of one cache root, and `alignc cache clear` empties that root.

Projects that use `pkg.db` (chapter [23](23-packages.md)) get five more subcommands; they matter nowhere else:

```text
alignc db prepare file.align            regenerate the checked SQLite/PostgreSQL metadata
alignc db migrate --entry file.align    apply an explicit migration catalog
alignc db status  --entry file.align    report the migration state
alignc db check   --entry file.align    require the exact expected migration state
alignc db repair  --entry file.align    checksum-bound repair of one dirty migration
```

## Seeing what the compiler saw

```text
alignc emit-mir  file.align
alignc emit-llvm file.align --stage raw
alignc emit-llvm file.align --stage optimized
alignc emit-obj  file.align
alignc explain-opt file.align --verbose
alignc size file.align --profile tiny
```

`emit-mir` prints the compiler's mid-level representation. Raw LLVM IR shows lowering before optimization; optimized IR shows the result of LLVM's optimization passes. `explain-opt` reports the compiler's current storage and explicit-parallel execution choices, then translates vectorization and other LLVM optimization remarks back to source lines. `size` builds the same artifact as `build` under the selected profile and reports where its bytes went. For standalone objects or IR, repeat `--export name` to keep selected entry-unit functions externally visible. A C caller of such a function has to keep the rule which the compiler checks for Align callers: what a `borrow mut` or an `out` argument addresses is reached by no other argument.

Roots for linking an executable and roots for inspecting a unit are different questions. A build keeps `main` plus whatever `--export` names, and `emit-obj` keeps the same set because its output is linked, not read. The inspection verbs report the unit you pointed them at: when that file defines no `main` and you pass no `--export`, every `pub` function it defines is a root, so `emit-llvm --stage optimized` emits the unit's own bodies and `explain-opt` reports its own optimizer decisions instead of an empty module. The seeded set is noted on stderr, so a redirected IR or report stream is unchanged. `--export` is accepted by `emit-obj`, `emit-llvm` and `explain-opt`, and narrows that set exactly as before. `emit-mir` needs no rule: it prints every lowered function.

Explicit CPU selectors reject missing, empty, unknown, embedded-NUL and
wrong-architecture names before artifact work. LLVM validates names for the
selected architecture. `emit-llvm` and `explain-opt` use the selected profile's
pipeline, code-generation level and size attributes; raw IR precedes optimization
but includes those attributes. `explain-opt` reports per-unit observations with
runtime LTO off; it does not describe a linked ThinLTO executable.

## Profiles, targets, and whole-program optimization

```text
--profile dev|release|fast|small|tiny   # O0, O2, O3, O2 for small code, O2 for the smallest code
--target-cpu baseline|native|<LLVM CPU>
--deployment-target VERSION            # Apple targets only: the OS version the artifacts target
--sdk-version VERSION                   # Apple targets only: explicit SDK provenance for objects
--rt-lto / --no-rt-lto                 # force runtime-bitcode LTO on/off (default: on at release/fast)
--thin-lto                             # cross-unit ThinLTO
```

On an Apple target, the deployment target specifies the minimum OS version for generated artifacts and participates in the build cache identity. It resolves to the first of `--deployment-target`, the platform's `MACOSX_DEPLOYMENT_TARGET` (or `IPHONEOS_`/`WATCHOS_`/`TVOS_`/`XROS_`) environment variable, the host's `sw_vers -productVersion`, and a documented per-platform floor. Every layer is read at `major.minor` precision, and a malformed value at any layer is an error naming that layer rather than a fall-through to the next: an unset environment variable moves on, but a variable that is set to an empty or unusable value is a supplied value and is rejected. `--deployment-target` on a non-Apple host is an error rather than a silently ignored flag. Because the version is part of the identity and the OS patch level is not, a patch-level OS update does not invalidate the build cache, and changing the deployment target does.

`--sdk-version` separately records explicit SDK provenance in Apple objects' `LC_BUILD_VERSION`. It accepts `major`, `major.minor`, or `major.minor.patch`; omission leaves the object SDK unspecified (`sdk n/a`) exactly as before. It does not select an SDK or sysroot and has no ambient `SDKROOT`/`xcrun` fallback. The selected canonical version participates in codegen and ThinLTO cache identities but not the frontend cache. An invalid value, or any value on a non-Apple target, is an error before source or artifact work.

The default is portable `baseline` plus `release`. `native` is for the current machine; a named LLVM CPU such as `x86-64-v3` is useful for a known deployment fleet. Runtime LTO is **on by default** under the optimizing `release`/`fast` profiles and off under `dev`/`small`/`tiny`; `--no-rt-lto` / `--rt-lto` force either direction. `--thin-lto` stays explicit because it changes compile cost and optimization scope; it requires `release` or `fast`, applies to linked `build`/`run`/`size` operations, is parallel and cached, and composes with runtime LTO.

Runtime LTO lets the optimizer see runtime helper bodies, which can remove calls from
string predicates. The [recorded benchmark](../../bench/rt_lto/README.md) shows
one workload and target; measure your program with both settings before drawing
a performance conclusion.

For a representative production workload, instrumented PGO is available:

```text
alignc build app.align --profile fast --pgo-instrument
./app                                      # writes the announced .profraw file
llvm-profdata-23 merge default.profraw -o app.profdata
alignc build app.align --profile fast --pgo-use app.profdata
```

The compiler prints the actual raw-profile destination. Instrument and use modes are mutually exclusive, cached independently, and currently cannot be combined with `--thin-lto`; `--rt-lto` does compose. A missing, unreadable, corrupt, or version-invalid profile is a hard error. A stale or wrong-but-readable profile produces a prominent warning and still builds because profile mismatch affects performance, not program semantics.

## The linker

Use `--cc /absolute/path/to/cc` (or `--cc=/absolute/path/to/cc`) to select an
explicit C driver for `build`, `run`, `size`, or `test`. Specify it once, anywhere
before `--`; only `run` accepts that delimiter, and arguments after it belong
to the program. Other verbs reject the delimiter before doing work. The UTF-8 path must
name an executable regular file; missing, relative, duplicate, and inapplicable
selections fail before compilation. Spaces and symlinks are accepted without
shell expansion. The selected path is used directly, without a `PATH` fallback,
and is retained across `build --watch` revisions. Omission keeps normal `cc`
lookup. This selects the driver only: its own linker/tool discovery, stripping,
and size inspection still need their normal toolchain configuration. It does
not authenticate executable bytes or prevent replacement after validation.

By default, `alignc` links through the system C driver. On ELF targets it additionally asks the selected driver to run LLVM's `ld.lld` when available. Debian/Ubuntu distributes it separately as `lld-23`; installing `llvm-23-dev` alone does not supply it. `ALIGNC_LINKER` pins the choice:

```text
ALIGNC_LINKER=lld       ELF: use ld.lld, or fail loudly if none is found
                        Mach-O: a hard error, not a silent no-op
ALIGNC_LINKER=system    always use the system linker
unset (default)         ELF: ld.lld when the toolchain ships one, else the system linker
                        Mach-O: always the system linker
```

Any other value is an error. This selects the linker; the input objects, hygiene flags, per-profile stripping and code-generation optimization stay the same. Mach-O uses the system linker. A link failure names the selected linker, and an lld failure also suggests `ALIGNC_LINKER=system`.

## The formatter

`alignc fmt` prints the normalized form; `--write` rewrites the file. It normalizes only meaningless variation — spacing, `;` placement, trailing commas, alignment — and preserves your line breaks. It refuses to format a file that does not parse. Run it routinely so diffs stay semantic.

## The lints

Every check and build runs the lint suite. There is no per-file suppression surface.

**Hard errors** enforce correctness:

```text
unhandled Result        handle it with ?, match, else, or a binding
```

**Warnings** report conversions, avoidable storage and unused imports without blocking a build:

```text
lossy conversion        an `as` that can discard information
huge struct copy        a by-value copy larger than about two cache lines
unnecessary heap        a box read through `.get()` that never escapes
intermediate array      `.to_array().sum()` when a fused sum can avoid storage
wasteful default        a large literal array using a wider inferred element than needed
unused import           an imported capability unused by that file
```

Warnings identify the relevant source lines. Check whether a different operation
or data layout would address the issue. A performance warning is a reason to
measure with `explain-opt`, `size`, and a representative benchmark; it does not
prove a runtime regression. General loop-allocation, clone and indexed-loop
warnings are not implemented.

## Tests with `core.test`

Place a named `test` declaration at module scope and import `core.test` for assertions. Save this complete example as `arithmetic.align`; it needs no `main`:

```align
module arithmetic

import core.test

fn twice(value: i64) -> i64 = value * 2

test "twice a positive number" {
    test.expect_eq(twice(21), 42)
}

test "zero stays zero" {
    test.expect(twice(0) == 0)
}
```

```text
alignc test arithmetic.align
```

The command runs tests in that file and every module it imports, including indirect imports. It does not discover files from a `tests/` directory or a filename suffix. Tests in dependencies run first, then tests in source order within each module. A successful run ends with `test result: ok. 2 passed; 0 failed` for this example.

`test.expect` checks a `bool`; `test.expect_eq` uses ordinary scalar or string equality. Write assertions as statements in the test block, not inside helper functions or closures. A helper can return `Result`, and the test can use `?`. Completing the block succeeds; the first failed assertion or a returned `Err` fails that test and runs ordinary cleanup.

The runner builds once, then runs tests sequentially in separate processes. Each test defaults to a 60-second timeout and a 1 MiB limit for each of stdout and stderr. `--timeout-ns` and `--max-output-bytes` adjust those limits; `-j` affects compilation, not test concurrency. Failing tests or finding no tests gives a nonzero exit status. Test code currently cannot call `process.command`, even through a helper; external-process integration belongs in a separate test script.

`check` and `build` also type-check test declarations, but production artifacts omit them. `alignc test` never calls your `main` automatically, and tests cannot be entered in `align-repl`. The [test design](../impl/core-design/test.md) specifies the remaining runner options and output rules.

## align-repl

A second binary, `align-repl`, is an AOT REPL. It ships in the same release archive, `.deb`, and
Homebrew formula as `alignc`, so a packaged install already has it. It takes no arguments:

```text
$ align-repl
align> 1 + 2
3
```

There is no interpreter and no JIT. The session is **one growing Align program**: each entry is
spliced in, the whole program is recompiled through the same driver calls `alignc build` uses, and
the resulting native binary is executed. Behavior is therefore identical to a production compile —
the same profile, the same `rt-lto` default, the same object.

The whole program runs again after every entry, including earlier I/O and other side
effects. The REPL hides unchanged output and prints only the new lines:

```text
align> x := 5
align> print(x * 2)
10
```

Rebinding a name **edits the earlier line in place**, then reruns the later lines with the new value.
This preserves Align's no-shadowing rule. Because earlier output may change, the REPL prints the
whole run with a banner:

```text
align> x := 21
align-repl: re-execution differs from the previous run (a replaced binding, nondeterminism, or an external side effect) — full output follows
42
align-repl: replaced entry 1
```

`:list` shows the program that is actually being compiled, with source line numbers on the left and
entry ordinals beside them. Ordinals are never reused, so a removed entry leaves a visible gap:

```text
align> :list
   1             | // generated by align-repl; every line below is real Align
   2             | // `main` is fixed at `-> Result<(), Error>` so `?` works in every entry
   3             | // every statement re-runs on each entry; external side effects are repeated
   4             | fn main() -> Result<(), Error> {
   5    1   main |   x := 5
   6    2   main |   print(x * 2)
   7             |   return Ok(())
   8             | }
```

An entry whose value cannot be printed echoes its type instead, and nothing is bound or consumed:

```text
align> xs := [1, 2, 3]
align> xs
<array<i64>[3]>
```

### The commands

```text
:help              this text                :undo            remove the last entry
:quit              exit (also Ctrl-D)       :drop N          remove entry N
:list              show the program         :clear           drop every entry
:type EXPR         the type of EXPR         :out             reprint the last output
:const NAME := E   a top-level constant     :time [N]        time the built binary
:save PATH         write a .align file      :save! PATH      … overwriting
```

`:save` writes the program that was compiled. Compiling that file with `alignc` produces a
byte-identical object.

`:const` exists because a `fn` you define cannot see `main`'s bindings — the session's `x := …`
entries are locals inside `main`. A value a function must reach is a top-level constant:

```text
align> :const WIDTH := 6
align> fn area(h: i64) -> i64 = WIDTH * h
align> print(area(7))
42
```

`:time [N]` runs the already-built binary N times and reports min/median/max. Compilation is excluded, but every sample includes process startup and the entire program, including I/O. Compare the reported spawn floor with the sample duration to recognize overhead-dominated measurements; it is a separate noisy measurement, not an exact correction to subtract. Use larger representative work or a repeated kernel harness for short operations (chapter [26](26-performance.md)).

```text
align> :time 3
3 runs: min 1.6 ms, median 1.8 ms, max 3.7 ms
```

Ctrl-D and `:quit` both leave. Ctrl-C ends the session — and, while your program is running, ends
the program with it, because the REPL installs no signal handler.

There is no built-in line editing yet, so arrow-key history does not work. `rlwrap align-repl` adds
it from outside if you want it.

Two limits are worth knowing before you hit them. A region-scoped value cannot span entries:
`arena` and `heap.new` are block-scoped by the language and each entry is one statement, so a box
allocated in one entry is already dropped by the next. Type the whole block as one entry — the
prompt keeps reading while brackets are open:

```text
align> arena {
...     ys := [1, 2, 3, 4, 5].map(fn v: i64 { v * 2 }).where(fn v: i64 { v > 4 }).to_array()
...     print(ys.sum())
...   }
24
```

And a method chain split across lines is continued only inside brackets; at top level, write it on
one line or wrap it in parentheses.

`ALIGNC_CACHE`, `ALIGNC_JOBS`, and `ALIGNC_LINKER` are read by the same driver code `alignc` uses
and are not reinterpreted, so a session works unchanged with the cache disabled:

```text
$ ALIGNC_CACHE=off align-repl
align> 6 * 7
42
```

## What's deliberately missing

There is no Align package registry/resolver, fetch command, project manifest, or debugger integration yet. In-language tests use `alignc test` as described above. Source packages work today by vendoring their source under `pkg/`; imports and the filesystem remain the dependency graph, with no manifest or lockfile. Homebrew and apt distribute the compiler and runtime, not those source packages. Chapter [23](23-packages.md) covers the current package model. The toolchain contract remains deliberately small: one binary, import-discovered builds, content-identified artifacts, and inspectable optimization.
