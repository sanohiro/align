# MIR: Intermediate Representation, Desugaring, and Optimization

Implementation model for `align_mir`. MIR is the **backend-agnostic core** (`00-overview.md`).
Align's semantics—desugaring, fused pipelines, explicit ownership operations, tasks, and
target-independent vector operations—are represented here, while `MIR → LLVM`
(`05-backend-llvm.md`) is restricted to lowering them.

Role boundaries:

```text
typed HIR (03)  the tree as written, annotated with Ty / Region / move / Effect
   │  ① desugaring (lowering)  expand ? / else / template / selectors / projection chains
   │  ② MIR construction       CFG + explicit alloc / error-edge / parallel nodes
   │  ③ optimization            fusion / mask branchless / dead clone & heap elimination / const pool
   ▼
MIR (optimized)  → to codegen
```

Design principle: **nothing hidden** (`draft.md` §3.2). allocation / error path / parallel unit (chunk) remain as **explicit nodes** in MIR, read by both lint (`draft.md` §16) and codegen.

The pseudocode below explains the model; it is not a second definition of the Rust enum. The
authoritative concrete node inventory is `crates/align_mir/src/lib.rs`, and `alignc emit-mir`
shows what a program actually lowered to. Historical optimization proposals are labelled as such.

---

## 1. The Shape of MIR

A CFG (a set of basic blocks) per function. Each block is a sequence of statements + a trailing terminator. Close to SSA form (each value defined once; reassignment yields a new value), but assignment to a `mut` place is an explicit store.

```text
Function { name, params: [(value, Ty, ParamMode)], ret, slots, blocks[] }
Block    { params, stmts[], term }

stmt =
  Let(v, rvalue)                       // v = computation / call / allocation
  Store(slot, operand)                 // assignment to storage
  StoreField / StoreIndex / PtrStore   // explicit aggregate or buffer writes
  ArenaEnd / TgWait / TgEnd            // explicit lifetime and join points
  Drop / DropValue / DropElem…         // explicit ownership release
  ClearDropFlag                         // ownership transferred to native/raw

term =
  Goto(bb)
  Branch(cond, bb_then, bb_else)
  Return(operand?)
  Unreachable
```

Calls, arena/heap allocation, enum inspection, collection operations, vector operations,
`ParMapParallel`, and task creation are concrete `Rvalue` variants. A source `match`, `?`, or loop
therefore becomes ordinary blocks and `Branch`/`Goto`; there is no separate `Switch`, `TryEdge`,
`Loop`, or `ParLoop` terminator in the current representation. This keeps control flow uniform
while preserving allocations, drops, task boundaries, and parallel materialization as explicit
operations for codegen and inspection.

Each value/place keeps its HIR-derived `Ty` and (for views) `Region`. codegen **does not recompute** types (anti-rewrite).

### Floating-point mode

[Plan 77](77-float-relaxation-scope-plan.md) adds a retained checked-HIR
`FloatScope` with canonical `FloatMode { reassoc, contract }`, plus that effective
mode on eligible checked arithmetic and reduction records. HIR validation walks
the lexical scope stack and requires exact equality, rejecting invented and
dropped known bits before MIR. The source `float(...) {}` expression then needs
no runtime MIR begin/end node: authenticated construction walks its block under
the union of the enclosing and selected bits, then restores the enclosing mode
through plain blocks, `if`, `match`, `else`, `?`, `map_err`, loops and
value-carrying `break`, `return`, `arena`, `unsafe`, and task-group blocks on
every normal, join, early-exit, error and malformed path. The wrapper has
exactly its body's type, value category, ownership, effect and region; every
HIR analysis recurses through it exactly once, so it cannot hide a move, Drop,
replacement, source null, borrow root or escape. f32/f64 scalar and
explicit-vector add/subtract/multiply plus `ArraySum`, `ArrayDot`, `VecSum`,
`VecSumWhere`, and `VecDot` carry the authenticated mode active where their
source operation was written. Other MIR nodes carry no inferred relaxation.

Every named, inline, lifted and escaping function body validates from strict mode. A lambda does
not inherit the scope at its declaration site; relaxed lambda arithmetic has its own retained
FloatScope inside the body. Direct, indirect and imported calls do not copy caller mode onto callee operations;
the callee body already owns its modes. After LLVM body import/inlining, independently `reassoc`-
flagged operations may compose across that boundary, while an unflagged participant prevents the rewrite.
Format 15 generic
templates and plan 74 concrete bodies retain exact source and the consumer re-derives the mode.
MIR validation rejects unknown bits or a mode attached to an ineligible type/node before LLVM lowering. The mode changes permitted
result bits only; it never licenses effect, memory, trap, cleanup or control-flow motion.

That cross-boundary composition applies only to `reassoc`. Raw LLVM `contract`
is never emitted because a consuming add/subtract could otherwise absorb a
strict multiply. MIR recognizes only an immediate scalar/vector multiply
operand of add/subtract when both authenticated modes carry `contract`, covers
`a*b+c`, `c+a*b`, `a*b-c`, and `c-a*b`, and represents the selected use with
the existing explicit FMA operation. Array/fixed-vector dot use the same fused
accumulator step. A multiply behind a local, load, call or later LLVM inlining
is not selected and remains separately rounded.

### 1.1 Borrow and resource operations

The library boundary adds generic MIR operations, never package-specific variants:

```text
ResourceFromRaw { resource_def, raw }
  // unsafe; establishes independent ownership
ResourceFromRawBorrowed { resource_def, raw, parent_ref }
  // unsafe; establishes Move child plus parent-generation dependency
ResourceBorrow { resource_def, owner_place }
  // Copy ResourceRef
ResourceViewFromRaw { resource_def, owner_ref, ptr, len, view_kind, validation_plan }
  // unsafe boundary; checked owner-tied str/slice view result
ResourceRaw { resource_def, resource_ref }
  // unsafe; non-owning extraction
ResourceIntoRaw { resource_def, owner_place }
  // unsafe; standalone owned resource root only; consumes + clears Drop flag
CloneIn { value, region_handle, plan }
  // explicit recursive region copy
RegionBuilderNew/Push/Build { ... }
  // visible region allocation/copy operations
StaticQueryDescriptor { artifact_id }
  // producer-owned immutable descriptor
```

Ordinary `Drop`/`DropValue` consults the resource definition's producer-owned Drop thunk; no
`DbConnDrop`, `RegexDrop`, or sibling type family is added. `ResourceIntoRaw` accepts only an
initialized standalone resource local or by-value resource parameter owned by the function. HIR
rejects fields, elements, projections, borrowed/out parameters, and temporaries, so MIR never needs
field-level cleanup ownership. The operation leaves the accepted root uninitialized on every
continuing path, exactly like another Move transfer.

`ResourceFromRawBorrowed` carries the exact imported/local resource declaration identity, the raw
handle, and a checked `ResourceRef` for the parent generation. The result is a Move resource whose
cleanup must precede any invalidating move, mutable borrow, or Drop of that parent generation.
That dependency is a typed HIR/MIR fact and is preserved through moves, aggregates, calls, and
interfaces; it is not reconstructed from raw values in LLVM.

`ResourceViewFromRaw` is the explicit unsafe-to-safe boundary for package-owned native buffers.
Its `validation_plan` performs checked signed-to-size conversion, size arithmetic, null/zero-length
handling, alignment for non-byte views, and UTF-8 validation for `str` before the operation returns
a safe `Option<str>`/`Option<slice<T>>`. A successful view carries the exact `owner_ref` generation.
Failure returns `None` without creating a view. MIR-to-LLVM lowers these checks and the resulting
fat-view representation mechanically; codegen may not invent, omit, or weaken them.

`Borrow` and `BorrowMut` parameters use a non-null pointer to caller-owned storage in the internal
ABI. A recursively Move pointee also passes access to the caller's path-local cleanup bit. They are
never materialized as an owning copy in the callee. The callee may read through a shared borrow; a
mutable borrow additionally permits replacement/mutation allowed by the checked source. Neither
mode emits function-exit cleanup for an unchanged pointee: ownership remains with the caller.
Replacement is different. MIR emits the ordinary `DropValue(old_place, DropPlan)` guarded by the
caller's current cleanup bit before storing the new value, then stores the new cleanup bit. Thus an
old string/array/resource is dropped exactly once and a later caller cleanup sees only the
replacement. `BorrowMut` carries non-alias facts proven by recursively scanning every peer
parameter mode in checked HIR, but LLVM attributes are emitted only where their exact ABI meaning
is sound.
Owner-generation invalidation is complete in HIR before MIR construction and is retained in debug
provenance; LLVM does not decide borrow legality.

Plan 71 PR 2 specializes the cleanup companion without changing these source
rules. A droppable `BorrowMut` whose body and direct callees cannot change
ownership state receives only the data pointer; a possibly changing or unknown
edge retains the pointer pair. The effect is serialized per parameter. The
canonical function-value ABI remains the conservative pair, with a local
adapter when an invariant named target is converted to that function type.
Generic templates carry only Deferred effect cells and no callable ABI; each
concrete monomorph derives its own effect from substituted types and checked
MIR before the concrete call-graph fixed point.
An explicit `--export` root retains the conservative cleanup-state signature
through a named external wrapper; the inferred effect specializes only its
private core. Function-value adapters and export wrappers share the bridge rule
but have distinct identities and linkage.

`Fn`/`FnTy` stores `[(ParamMode, Ty)]`, not only `[Ty]`, plus the target's
`ReturnBorrowSummary`/`ReturnRegionSummary` and `ReturnCleanupAbi`. A named function converted to a function value retains
`Out`, `Borrow`, and `BorrowMut`; `CallFnValue` lowers each operand with the identical direct-call
logical ABI and applies the stored result provenance. Plan 71's invariant-target
adapter is the only physical cleanup-state shim; it neither copies nor drops the
borrowed owner. Concrete closure targets resolve target-relative
capture-slot summaries through the selected environment; those roots travel when the function
value moves and constrain the result. Function-value joins require exact mode equality, union
parameter sets, and preserve the selected target's capture metadata. An unresolved higher-order parameter uses every compatible view/region
input rather than `None`, including embedded provenance in a by-value Move operand. The call
snapshots that provenance before its ordinary move/null and attaches it to the result. No
indirect-call shim copies a borrowed owner, changes a parameter mode, or drops result provenance.

A recursively Move return lowers as the normal return value plus one dynamic cleanup bit.
`ReturnCleanupAbi::DynamicBit` is part of direct/indirect/interface ABI identity. Every return edge
forwards its selected path-local bit; callers store it beside the returned value. In particular an
arena-owned `Ok` and an individually owned `Err` may return different values of that bit through
the same `Result` ABI. `ReturnRegionSummary` supplies lifetime roots only and never reconstructs the
ownership bit.

Exits which end with the same cleanup share one copy of it, and keep a small result and its bit in
slots until the shared return ([plan 443](443-shared-exits.md)).

A resource Drop operation names the resource-declaring producer's generated hidden support thunk,
whose symbol and ABI fingerprint come from the imported resource summary. The thunk calls the
`pub` raw-only hook in the package's `internal` module. MIR never attempts to resolve or import that
source hook from a consumer unit.

---

## 2. Desugaring (lowering)

HIR sugar is expanded into the CFG here—the things the frontend/typecheck did not expand (`02`/`03`).

### 2.1 `?` (Result propagation)
Expand `expr?` into testing the tag, extracting the ok value, and returning early on failure.
The following names are explanatory pseudocode; the concrete MIR uses result-inspection rvalues
plus `Branch`.

```align
data := fs.read_file(path)?;
```
```text
t0 = call fs.read_file(path)        : Result(String, E)
is_ok = ResultIsOk(t0)
Branch(is_ok, ok, err)
ok:  data = t0.ok_value
err: r = make Err(convert(t0.err))  // E -> the function's E'
     Return(r)
```
The lowering that creates this branch also records
`ExceptionalEdge { block, unlikely: Else, kind: ResultPropagate }`. Bounds,
range, UTF-8-boundary, divide-by-zero, and length-mismatch lowerings use the
same closed record with their own kind. Ordinary `if`, `match`, and `else`
branches carry no record. MIR validation rejects a stale, non-branch, or
duplicate record; codegen lowers a valid record to the exact `2000:1` LLVM
branch weights with `1` on its named successor.

After MIR rewrites, the cold-function pass marks an Align definition only when
every reachable return constructs `Err` (or diverges) and every direct call
site lies in an exceptional region or an already-cold caller. The least fixed
point covers helper chains and self-recursive error helpers. Exportable
per-unit definitions, address-taken functions, mixed hot/cold callers, and
unprovable call graphs remain unmarked.

### 2.2 `else` unwrap
Turn `lhs else rhs` into an Option/Result branch. If `rhs` diverges (`return`), keep it as is; if it supplies a value, merge with the then side.

```align
user := find_user(id) else return Error.NotFound;
port := get_env("PORT") else { 8080 };
```
```text
Branch(has_value(lhs), bind_block, rhs_block)
```

### 2.3 Field selector `.ident`
The `.active` in `xs.where(.active)` is already reified into a closure in HIR (`03 §4`). In MIR it is inlined, leaving no call (a prerequisite for fusion).

### 2.4 Projection chains
Desugar `users.where(.active).score.sum()` into a **single loop** (the fusion body is §3). The intermediate `array<i32>` (the result of `.score`) is **not** created.

### 2.5 template / html / json
Decomposed at compile time into static parts and value parts (`draft.md` §13).

```align
msg := template "Hello {name}, score={score}";
```
```text
b = builder()
b.write_static("Hello ")     // known length (string meta, 03)
b.write_value(name)
b.write_static(", score=")
b.write_int(score)
msg = b.to_string()
```
`html`/`json` insert context-specific escaping (`write_html_escaped` etc.) on the value parts. If the total length of the static parts is known, the builder's initial capacity is preallocated (1 `Alloc`).

### 2.6 match
Lowered to tag tests and a chain/tree of ordinary `Branch` terminators. An owning scrutinee uses
the existing `EnumPayload` extraction in the selected arm; a borrowed-place scrutinee uses the
checked `BorrowedProjection` path and projects the active payload pointer in place. The latter
never emits an aggregate extraction, creates a Move binding cleanup bit, or nulls the source. The
borrowed path is admitted only for the exact stable place and recursive payload grammar owned by
`docs/impl/26-borrowed-sum-projection-plan.md` and its ordinary dynamic-array extension in
`docs/impl/28-borrowed-dynamic-aggregate-projection-plan.md`; malformed metadata fails validation
rather than falling back to the owning extraction. Exhaustiveness is already guaranteed by
typecheck (`03`).

Ordinary `Index` and `ElemField` over an admitted `array<str>` or AoS Copy record array reached
through a `BorrowedProjection` retain the projection's owner generation and every contained
input/arena root. A terminating index emits no bounds action, load, result, or retained fact. The
fallthrough path uses the existing MIR bounds CFG and Copy load; no new MIR or LLVM node is needed.

Ordinary `Index` over `array<string>` uses the same path with physical element `String` and logical
result `Str`. Checked HIR admits only that representation-compatible mismatch. MIR emits the
existing `SliceIndex`, inherits the source borrow owners, and gives the result no cleanup; LLVM
loads the shared `{ptr,len}` layout without a clone, source null, element Drop, allocation, or
runtime call. MIR validation and codegen preflight recover the source collection's physical element
and admit ordinary exact pairs plus only `DynArray(String) -> Str`, rejecting every other mismatch
before LLVM pointer construction. The exact contract and closure matrix are in
`docs/impl/30-borrowed-string-array-index-plan.md`.

An indexed Move element passed to an explicit shared-`borrow` parameter lowers as a checked dynamic
element place through direct, imported, and indirect targets: the base borrowed place,
once-evaluated index operand, and exact element type. The source root is reserved from index
evaluation through every later argument and the call action, so no possibly overlapping move, Drop,
replacement, transfer, or mutable borrow can invalidate it. Only index fallthrough emits the
existing bounds-failure CFG at the indexed argument position and carries a guarded place descriptor
through later argument evaluation. Validation requires that exact guard to dominate the call use and requires
every intervening fallthrough path to preserve the root; a terminating later argument has no place
use or call. A terminating index has no guard, descriptor, later argument, place use, or call. The
unchanged borrowed ABI receives the element pointer. LLVM forms that pointer only while lowering
the call; it does not decide bounds semantics. MIR never loads, moves, nulls, or assigns cleanup to
the element.

---

## 3. Loop Fusion

The core of "writing it the normal way makes it easy for the compiler to optimize" (`draft.md` §1). Collapse a chain of `map`/`where`/`scan`/reduction into **one loop**, eliminating intermediate arrays.

### Targets and rules
```text
map(f)       per-element transform. passes through to the next stage
where(p)            only elements satisfying the predicate pass to the next stage (can be masked, §4)
Project(field)      extract an element's field (no intermediate array)
reduce/sum/min/max/count/dot/any/all  terminal. fold into an accumulator
```

Consecutive map/where/project are **producer-consumer fused** into a single loop body, and the
terminal reduction closes the loop. `Effect=Pure` (`03 §8`) is a prerequisite for transformations
that reorder, speculate, erase, or parallelize calls. Ordinary sequential callables may be Impure;
they may share one loop only when guarded source order and exactly-once evaluation are preserved.
Pure is necessary but not sufficient for inactive-lane execution because a Pure call can trap,
allocate, or fail to terminate. See `12-pipeline-closure-memory-io-simd-audit.md` §3.2.

```text
total := users.where(.active).score.sum();
=>
acc = 0
Loop over i in users:
  u = users[i]
  if u.active:                 // where → branch or mask
    acc += u.score             // .score projection fuses into a load, no array created
total = acc
```

### Array expressions (no temporary arrays)
`a = (b + c) * d - e` (`draft.md` §9) becomes a loop that writes the per-element expression tree to the output array in one pass. No temporary arrays for intermediates like `b+c`.

```text
Loop over i:
  a[i] = (b[i] + c[i]) * d[i] - e[i]
```

With an `out` argument (no-alias, `03 §6`), the input and output are guaranteed to be separate regions, so vectorization can proceed without dependence checks.

### Fusion boundaries (`// OPEN:` details)
```text
fuse       consecutive map/where/project + terminal reduction when source order/count is preserved
don't fuse sort / group_by / partition (involve whole-collection rearrangement), reordered side effects, inter-element dependence (part of scan)
```
`sort` etc. cut the fusion point, with separate loops before and after.

---

## 4. SIMD / mask lowering

Carry vec/mask in MIR as **first-class** (`draft.md` §9), in a form that codegen can deterministically lower to vector instructions.

### masks and guarded inactive lanes
Safe primitive `where` reductions can lower to a mask + predicated identity operation
(suited to SIMD/GPU); materialization uses stream compaction. The shipped reducing lowering extended
that mask too far, but the 2026-07-13 correction now guards every general callable and
post-`where` inactive-lane-unsafe computation. Field operations plus builtin
`sum`/`count`/`min`/`max` retain mask + `select`; materializing terminals continue to skip rejected
elements.

```align
m := scores > 80;
total := scores.sum_where(m);
```
```text
m   = VecCmp(gt, scores, splat(80))   // mask<...>
acc = MaskedReduceAdd(scores, m)       // no branch
```

### Vectorizable properties (width is a backend concern)
**Invariant: MIR carries only the *properties* that let a loop vectorize; it never fixes a vector
width.** A fused element-independent loop stays width-agnostic in MIR, tagged with the facts codegen
needs:

```text
element independence   no inter-element dependence (scan is the exception)
Effect = Pure          (03 §8)
noalias                out-derived disjointness (03 §6)
trip count             loop length / bound
reduction monoid       identity + associative combine (for a reducer terminal)
access plan            contiguous / known-stride
predicate chain        the where/mask conditions, folded to a mask
```

Turning those into a *width* is **permanently the backend's concern** (`05 §5`): fixed width + a
scalar remainder on NEON/AVX, or `<vscale x N x T>` with active-lane predication on SVE/RVV — one MIR
shape, a per-target strategy. Baking a concrete `W` into MIR would make the shape vary per target
class and break "MIR is the backend-agnostic core" (this file's intro), so it is deliberately absent.
`select(mask, a, b)` / `dot` / `sum_where` are kept as dedicated rvalues.

---

## 5. arena / region encoding

The region checked in `03 §7` is converted into actual allocation/release here.

> **Implemented (Memory Model v2).** Free-standing owned values use a per-binding `Drop` (a
> `DropFlagInit` null-inits the slot; a moved-out source is nulled at the move site so the exit
> `Drop` is a no-op `free(null)`). Plan 71 PR 2 splits this statement's origin into
> `InitializeEmpty` and `MoveOut`: initialization nulling remains mandatory, while the existing
> drop-state pass may remove MoveOut nulling only when the paired dead flag dominates every path
> and storage is unread until complete reinitialization or exit. An owned payload inside an `Option`/`Result` is dropped by
> freeing each owned field's buffer. Inside an `arena {}` the same values are bump-allocated and
> bulk-freed (no per-binding `Drop`). See `08-memory-model-v2.md`.

```text
arena {}        →  group of Alloc(.., Arena(id)) + a bulk release at the block exit
                   no individual Drops emitted (arena is bump + bulk reset)
arena out {}    →  the same ArenaBegin/ArenaEnd; `out` is the existing handle as `region`
Heap            →  Alloc(.., Heap). Drop at the release point derived from the move check
Stack/Value     →  on the stack. Drop at scope end
```

```text
arena {
  data := fs.read_file(path)?;     // Alloc(Arena(a))
  users := json.decode(...)?;      // Alloc(Arena(a))  (zero-copy view points into data)
  process(users)?;
}
// exit: bulk reset of arena(a) (no individual frees)
```

Because the `Alloc` node carries a region, lints like "allocation inside a loop" and "unnecessary heap" (`draft.md` §16) detect them by scanning this MIR. Escapes are already rejected in HIR (`03 §7`), so MIR can assume safety.

An imported function with a `region` parameter receives the caller's arena handle as an ordinary
internal ABI operand. Its allocations remain `ArenaAlloc { handle, ... }`, and its returned
ownership/region fact is already fixed by `ReturnRegionSummary`. There is no ambient current-arena
lookup. Region-builder chunk allocations and the final compacting allocation are distinct MIR
operations so `emit-mir`, allocation lints, and benchmarks can observe the documented one-pass
cost.

---

## 6. Parallel nodes (`par_map` / `task_group`)

The implemented data-parallel operation is a dedicated materializer:

```text
direct scalar/AoS source.par_map(f)
                                → Rvalue::ParMapParallel { src, func, stages: [], captures, capture_tys, elem_in, elem_out, work_weight }
direct chunk source.chunks(n).par_map(f)
                                → Rvalue::ParMapParallel { src: array<slice<T>>, func, stages: [], captures, capture_tys, elem_in: slice<T>, elem_out, work_weight }
staged scalar/AoS map/filter/project chain
                                → Rvalue::ParMapParallel { src, func, stages, captures, capture_tys, elem_in, elem_out, work_weight }
recognised invariant `str.contains` filter chain
                                → Rvalue::ParMapParallel { stages: [..., FilterStrContains], captures, ... }
direct or admitted staged integer par_map(f).sum()
                                → Rvalue::ParMapReduce { src, func, stages, captures, capture_tys, elem_in, elem_out, work_weight }
direct stage-free integer chunks(n).par_map(f).sum()
                                → Rvalue::ParMapReduce { src: array<slice<T>>, func, stages: [], captures, capture_tys, elem_in: slice<T>, elem_out, work_weight }
unsupported filtered par_map    → sequential pipeline fallback, preserving capture semantics
source.chunks(n)                 → Rvalue::Chunks (a collection/view operation, not a loop hint)
task_group                       → TgBegin; SpawnTask…; TgWait/TgWaitResult; TgEnd
```

`par_map` requires a Pure callable (`03 §8`). The implemented `pkg.csv` worker-sendability gate
independently rejects every capture whose completed callable-
target/environment provenance reaches `ArenaHandle` before any MIR node is formed. The rule follows
nested closures, moves, joins, and direct/imported/indirect helper transfer summaries; unavailable
provenance fails closed and a noncapturing function's empty environment passes. It
applies to the explicit `par_map` surface even when an unsupported shape currently selects the
sequential fallback, and shares the same non-Send authority as `spawn`. The dedicated node lets codegen call the runtime's
parallel-map API with a generated whole-range kernel. Direct-source worker-Send Copy captures are lowered once
into a call-scoped immutable context; the kernel loads them and passes them as direct trailing
arguments. The kernel contains the typed counted loop and direct calls for primitive scalar, `str`,
or Copy-struct map/filter values plus the terminal body. AoS projection stages extract the logical
field after the backend layout permutation; `where(.field)` stages use the same count/prefix/
scatter pair as callable filters, so output order stays source order. The recognised invariant
`where(fn s { s.contains(NEEDLE) })` form over `str` elements is represented by a
compiler-generated `FilterStrContains` stage with one literal/free-variable `str` capture; codegen
calls the existing `str_contains` ABI in both stable-filter passes. The runtime schedules
disjoint `[start,end)` ranges. A chunk source loads each borrowed `slice<T>` header as one range
element; the owned chunk-header buffer remains materialized by `Rvalue::Chunks` and is dropped after
the synchronous consumer. The specialized `ParMapReduce` node covers direct integer
`par_map(f).sum()` for scalar and chunk sources and the total integer `map`/`where` chains
in [Plan302](302-staged-parallel-sums.md). Its generated kernel folds each range with plain
wrapping integer addition and publishes one partial result per range, so no transformed result
array is materialized. SoA projections, richer string-search expressions, floating-point sums, and
arbitrary reducers remain on their existing paths. This does not add a generic `ParLoop(reduce=…)` node or silently
parallelize ordinary reductions.

Each parallel node also carries a compiler-generated `work_weight` in `{1, 2, 4}`. The post-lowering
MIR pass classifies the callable from its local statement count, branches, and opaque calls; staged
chains add their stage weights and cap the result at `4`. An unavailable imported body defaults to
`1`, so separate compilation fails closed toward the conservative scheduler floor. This is a coarse
runtime scheduling hint, not a source annotation or a nanosecond estimate; codegen passes it with
the input/output byte widths to the runtime.

---

## 7. Optimization model (historical proposed order)

```text
1. inline      small functions / selector closure expansion (set up the prerequisites for fusion)
2. fuse        fuse map/where/project + reduction, fuse array expressions (§3)
3. mask        where→mask, branchless-ization (§4)
4. vectorize-tag    tag element-independent loops with their vectorizable properties (§4); width is chosen later, in the backend
5. mem         dead clone elimination / unnecessary heap → stack / arena promotion
6. const       const string pooling, constant folding, use of string meta
7. simplify    cleanup of unreachable (cold) code, common subexpressions
```

This list is the design decomposition, not a claim that the compiler currently has seven separately
scheduled MIR-to-MIR pass objects. When a transformation is implemented during lowering, its
observable contract is still the same: no hidden intermediate collection, guarded effects, and an
explicit ownership/parallel operation in the emitted MIR.

---

## 8. Debug output

`alignc emit-mir` (`01`) displays MIR as text. To allow comparing before/after fusion, support emitting inter-pass snapshots. This is a means for humans/AI to confirm "is the optimization working", and it underpins Align's predictability (`design-notes.md`).

---

## 9. HTTP Upgrade MIR (`pkg.ws`)

The `pkg.ws` implementation uses dedicated backend-agnostic MIR operations for
`HttpRespondUpgrade { ctx, rb, out }`, `HttpUpgradeReadExact { upgrade, buffer, count }`,
`HttpUpgradeWrite { upgrade, data }`, `HttpUpgradeDeadline { upgrade, timeout_ns }`, and
`HttpUpgradeShutdown { upgrade }`, plus `HttpCtxUpgradeReady` and the four header-table queries. MIR owns evaluation order,
Result construction, source nulling, ctx-spent transition, mutable generations, sticky-error
control, and Drop on every normal/error/early/control-flow path. Protocol handshake/frame semantics
remain ordinary `pkg.web`/`pkg.ws` source and do not become MIR variants.

Checked lowering must reject a vanished or malformed operation before any MIR/native identity is
published. RespondUpgrade nulls the builder on every result but never nulls ctx; its runtime out
slot initializes a local `HttpUpgrade` only on zero status. Read validates arguments and selects
live/spent/poisoned state before clearing a live destination buffer generation, then publishes no
partial bytes on error. Spent read/write/deadline return Invalid without mutation/clock/I/O;
poisoned calls replay the stored status and shutdown alone is idempotent on spent. Deadline and shutdown keep
one live/spent/poisoned owner and free exactly once. A no-wildcard operation sweep, print form,
effect/work scan, Move/drop scan, whole/per-unit lowering, and optimized/unoptimized equality are
owned by `pkg-design/ws.md`. These variants are active.
The runtime behind `HttpRespondUpgrade` computes checked exact head length, allocates that head and
the handle shell before fd transfer, and exposes no partially initialized handle to MIR. Detectable
malformed native header/readiness inputs hard-abort below MIR and never synthesize zero/false.

## Checked typed byte views (plan 78)

Two explicit MIR operations preserve the checked-HIR distinction:
`BytesView { bytes, element }` produces `Option<slice<T>>`, and
`SliceAsBytes { slice, element }` produces `slice<u8>`. They carry the exact
source dependency through Option projection, assignments, fields, joins and
calls. Validation rechecks the closed element set, operand/result equations and
descriptor relationship; it does not reconstruct authority or target order in
LLVM. `BytesView` retains its required little-endian order for driver target
admission after MIR validation and before cache access or LLVM construction.
They are Pure, allocation-free and do not introduce a runtime ABI call.

## 10. Remaining design refinements

```text
- precise rules for fusion boundaries (how far to do partial fusion of scan / group_by)
- SIMD width is permanently a backend concern (§4): MIR stays width-agnostic and carries only vectorizable properties; the open part is what property set the backend needs to pick fixed-width+remainder vs. scalable predication
- finalizing the optimization pass order and whether iteration (fixpoint) is needed
- how far to push MIR toward SSA / handling of mut places
```

Monomorphization is already settled: it happens before MIR construction (`03 §9`). The implemented
`ParMapReduce` path in §6 handles directly consumed integer `par_map(...).sum()`,
including admitted chunk sources. A general parallel-reduction surface remains future work.
Borrow/resource/region/static-Query lowering is implemented; its ownership boundaries and
exhaustive-pass verification are recorded in `17-library-boundary-prerequisites.md` §§8–10.

## Move-element slices (plan 44)

Existing SliceRange/SliceIndex and IndexFieldPtr operations address the admitted
Move-record/string backing storage. IndexFieldPtr certifies an exact AoS record
array or Slice(Struct) base and a complete nonempty declared field path; it loads
only the Copy leaf or String-to-Str view, without intermediate Move values.
SliceIndex admits Slice(String) only as Str, never
as an owning String or noalias load. Indexed shared calls keep the existing
BorrowedElementPlace descriptor and reserve both the header slot and backing
owner until the call. No new IR variant or runtime ABI is introduced.
