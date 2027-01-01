# Align Language Specification Draft v0.1

**R69–R76 provider implementation:**
[Plan 54](docs/impl/54-r69-r76-prerequisite-batch-plan.md) owns the delivered
provider capability: retained raw link reading/followed metadata/exclusive symlink
creation, explicit real-ID access observations, `os.identity`, owned UTF-8
replacement decoding and one-shot SHA-1. Its shared projection contract admits
the existing directory/cursor owner leaves without Move extraction or mutable
indexed borrowing; borrowed string slicing preserves the existing Str view.
All signatures, ownership, platform limits and errors are fixed in that ledger.
Retained link/follow/creation, self access, identity, replacement decoding,
SHA-1 and shared projection are implemented. Strict relative `access_at` supports
Linux; on macOS it returns `Error.Code(ENOTSUP)` after complete path/mask validation
and before filesystem work. `false` remains a completed negative permission
observation, never an unsupported sentinel. The plan records platform evidence.

## 1. Vision

Align is an AOT-compiled language designed for people and AI to write, compilers to analyze,
and hardware to execute efficiently.

Its goal is:

> Write less. Predictably fast.

Its data structures and pipeline operations expose memory layout and computation to the compiler,
so common programs can be optimized without hand-written low-level loops.

---

## 2. Target Use Cases

Primary targets.

```text
CLI tools
batch processing
API server foundation
data processing
JSON / HTTP processing
compiler / parser / tooling
systems-adjacent applications
```

Non-primary targets.

```text
OS kernel
browser frontend
large OOP application
dynamic scripting
heavy GUI framework
```

---

## 3. Core Philosophy

### 3.1 One Way

The same thing is, in principle, written one way.

```text
error      = Result + ?
optional   = Option
memory     = value / arena / explicit heap
parallel   = map / reduce / chunks
string     = str / string / buffer / builder
```

### 3.2 Less Code, Fewer Bugs

Reduce boilerplate while keeping the following visible.

```text
allocation
error
side effect
parallelism
unsafe
```

### 3.3 Compiler Friendly

The design makes the following easy for the compiler to infer.

```text
contiguous memory
non-null
no-alias
arena lifetime
cold error path
pure-ish function
loop independence
alignment
```

### 3.4 Hardware Friendly

Use contiguous layouts and explicit data-parallel operations to support CPU caches and SIMD,
while keeping future GPU execution possible.

The data-oriented core is built so the *shape* of ordinary code avoids the usual stalls: arrays and
slices are contiguous, so pipelines (`map` / `where` / `reduce`) walk memory **sequentially** (no
pointer-chasing, no random jumps), and a `where` / conditional reduction lowers **branchless** (a
mask + `select`, not a per-element `if`) so hot loops stay vectorizable and don't fight the branch
predictor.

**Build targets and portability.** The default build targets a **safe, portable, per-architecture
baseline** — `x86-64-v2` (SSE4.2) for amd64, `armv8-a` (NEON included) for arm64 — so one binary
runs across a varied, unknown fleet (cloud VMs, containers, feature-masked or migrated hosts).
Anything more is **opt-in, never the default**: `--target-cpu native` (tuned for the build host,
non-portable) and higher baselines (`x86-64-v3`/AVX2, …) for a fleet you control. Because
AOT-generated code is fixed at build time, **wide SIMD for a varied fleet comes from runtime
CPU-feature dispatch in the library layer** (one binary detects AVX2 / NEON at runtime and falls
back safely) — not from a fixed high baseline. Heavy SIMD work (JSON / UTF-8 / string scan, bulk
copy) lives in the library, written once with portable mechanisms (no per-architecture intrinsics),
covering x86-64 and aarch64. One good portable default; visible opt-in for more.

Explicit CPU selectors reject missing, empty, unknown, embedded-NUL and
wrong-architecture names before artifact work. LLVM validates names for the
selected architecture. `emit-llvm` and `explain-opt` use the selected profile's
pipeline, code-generation level and size attributes; raw IR precedes optimization
but includes those attributes. `explain-opt` reports per-unit observations with
runtime LTO off; it does not describe a linked ThinLTO executable.

---

## 4. Basic Syntax

### Variables

```align
x := 10
name := "sano"

mut count := 0
count = count + 1
```

The default is immutable.

A `mut` binding may hold arena-owned storage on one path and individually heap-owned storage on
another, provided every assigned value outlives the binding's scope. The compiler tracks the
shortest possible region for escape safety and a separate path-local ownership bit for cleanup.
Reassignment drops an old heap value exactly once, never individually frees arena storage, and
transfers the selected ownership bit when the value moves.

A name binds **once** per scope chain: re-declaring a name already visible — in the same scope,
or shadowing an outer binding or a parameter — is a compile error. Rebinding hides a state change
from the reader; use `mut` for a value that changes, a new name for a new thing. Two *disjoint*
sibling blocks may each declare the same name (no point in the program sees two bindings).

### Type Annotation

```align
x: i64 := 10
```

### Constants

A `:=` binding at the top level (outside any function) is a **named constant**: the same
keyword-less form as a local binding, but evaluated at compile time and substituted as a literal
wherever it is used. It is immutable — `mut` is not allowed at the top level.

```align
WIDTH: i32 := 6
HEIGHT: i32 := 7
AREA := WIDTH * HEIGHT      // folded at compile time
MAX_USERS := 1000
GREETING := "hello"
```

A constant's value is a scalar or string, computed from literals, unary/binary operators, and
other constants. Its type is **fixed at the definition** (a constant is stable across modules, so
it does not infer from a use site the way a local does): an unannotated integer defaults to `i64`
and a float to `f64`, so annotate when another width is wanted. `pub` exports a constant to
importing modules, where it is named qualified — `mod.NAME` — exactly like a `pub` function or
type. Division by zero, a cyclic definition, or a type mismatch is a compile-time error.

An initializer may reference an imported module's `pub` scalar, `str`, or exact raw-null
constant with `module.NAME`. The defining file must import that module. The reference folds at
compile time with the constant's definition-fixed type, including inside unary/binary expressions
and array-literal elements. Private or missing constants and import cycles reject. A reference to
an aggregate constant from another initializer remains invalid; its static table is not aliased.

One deliberately narrow native-boundary sentinel is also a constant value:

```align
pub NULL: raw := raw.null()
```

The exact zero-argument `raw.null()` initializer folds to the target null pointer and may be
exported or aliased like another constant. It allocates nothing and emits no runtime initializer or
constructor call. This is not general call evaluation: every other call, `unsafe` block, raw
operation, and non-null pointer expression remains invalid in a constant initializer. Ordinary
expression use of `raw.null()` still requires `unsafe`; reading the immutable folded `NULL` value
does not. Raw null is not an aggregate-constant element: `[raw.null()]` and `[NULL]` are rejected.
`Option<T>` remains the only ordinary absence model.

An initializer may also be an **array literal** — an *aggregate constant*:

```align
PRIMES := [2, 3, 5, 7, 11]              // slice<i64>
SCALE: slice<f64> := [0.5, 1.0, 2.0]    // annotated element type
DAYS := ["Mon", "Tue", "Wed"]           // slice<str>
```

Its type is **`slice<T>`, not `array<T>`** — ownership is a property of the type, and a top-level
constant owns nothing: exactly as `GREETING := "hello"` is a `str` view of static bytes (not an
owned `string`), `PRIMES` is a `slice<i64>` view of a compile-time table. The elements live in a
per-unit read-only data section and the constant is a borrowed `{ptr, len}` view of them, so it is
shared (never copied) at every use and lives for the whole program. Because it is a `slice<T>`,
indexing, `.len()`, slicing, and pipelines (`map`/`where`/`reduce`/…) all flow through the normal
borrowed-view paths with no allocation. An `array<T>` annotation is rejected — write `slice<T>` or
omit the annotation.

A constant table is **read-only**: because it views the read-only data section, writing through it —
`TABLE[i] = v`, or passing it to an `out slice<T>` parameter (which the callee writes) — is a compile
error, even through a `mut` binding or a sub-slice (a `mut` binding rebinds the *view*, it does not
make the underlying storage writable). Copy it into an owned array first to modify. The same rule
covers a string literal's byte view (`"…".bytes()`). When a constant is `pub`, its value is part of
the exported interface (the initializer is shipped and re-folded in importing modules), so a `pub`
constant's initializer may reference only `pub` constants.

The element type is inferred from the elements (an unannotated `[1, 2, 3]` is `slice<i64>`) or
taken from a `slice<T>` annotation; every element must share it. Elements are scalars or `str`,
each folded by the same compile-time evaluation as a scalar constant (literals, unary/binary
operators, and references to *scalar* constants). A **constant index** folds to the element itself
(`PRIMES[2]` is `5`, with no load); a dynamic index reads the table. What is *not* yet allowed in an
element position is a function call, an `as` cast, a nested array, or a reference to another
aggregate constant; struct constants and struct elements are likewise deferred.

### Function

```align
fn add(a: i32, b: i32) -> i32 {
  return a + b
}
```

A single-expression function is written in `= expr` form.

```align
fn add(a: i32, b: i32) -> i32 = a + b
```

Function completion follows the declared return exactly. A Unit function may
fall through an empty/reachable block tail or use bare `return`. A non-Unit
function must return a value on every reachable path, either through a typed
tail expression or `return value`; bare `return` and reachable fallthrough are
compile errors. A path proven non-fallthrough (`return value`, the propagated
Err edge of `?`, or a diverging loop) needs no synthetic value.

### Statement Terminator (Go style)

A statement is terminated by a newline (Go style). Normally `;` is not written. Indentation is insignificant (blocks use `{}`); there is no Python-like layout enforcement.

```align
fn classify(u: User) -> str {
  s := score(u)
  if s > 80 { "high" } else { "low" }
}
```

`;` is an **optional separator**, used only to cram multiple statements onto one line. Because of `{}`, any block can be inlined onto one line (freedom of one-liners).

```align
fn classify(u: User) -> str { s := score(u); if s > 80 { "high" } else { "low" } }

point := { mut a := x; a = a * 2; a }
```

If a line begins with `.` or a binary operator, it continues the previous line. A chain can be written across multiple lines without `;`.

```align
total := users
  .where(.active)
  .score
  .sum()
```

### Block Value

An expression placed at the end of a block (with no statement following it) becomes that block's value. Expression statements not intended to be the value are simply listed as-is.

```align
fn abs(x: i32) -> i32 = if x < 0 { -x } else { x }

user := find_user(id) else return Error.NotFound
```

`if` / `else`-unwrap / `match` are expressions, and a single expression naturally fits on one line.

### Style and Convergence

The official formatter (§16) normalizes **only meaningless variation**.

```text
normalized       spacing / placement of ; / trailing comma / alignment
not normalized   one-line ↔ multi-line choice (the author's freedom is kept; no Python-like enforcement)
```

"One way to write" does not mean "one allowed layout" but "**one correct formatting for a given layout**" (same as gofmt / rustfmt). The per-form canonical shape — `= expr` for a single-expression body, a `{}` block for a multi-statement body — is preserved, while line packing is not enforced.

### Struct

```align
User {
  id: i64,
  name: str,
  active: bool,
  score: i32,
}
```

There is no class / inheritance.

Record initializer expressions evaluate once, in written order, capturing each value before
evaluating the next initializer. Field layout and JSON output retain declaration order.
A later initializer cannot read an owner consumed by an earlier initializer.

An owned `array<string>` is a valid ordinary struct field. Its Drop walks the initialized strings
before freeing the array buffer. The shipped borrowed JSON schema still excludes it; the shipped
direct-owned JSON route in §18.1 admits it in a closed flat record. The accepted recursive owned
extension also admits it at any reachable field and inside an accepted record array. A finite Move
struct containing that field may be used in the existing `Option`, `Result`, and user-sum payload
positions; Drop still follows only the
active tag. Use `array<str>` when the strings are borrowed.

### Sum Type

A type whose body is **variants** (not `field: Type`) is a sum type — the keyword-less companion of
the struct, disambiguated by content. This is how variation is modeled (there is no inheritance);
adding a variant turns every incomplete `match` into a compile error.

```align
Color { Red, Green, Blue }                  // tag-only
Shape { Circle(f32), Rect(f32, f32) }       // positional payloads
```

Construct a value by the qualified `Type.Variant`:

```align
c := Color.Red
s := Shape.Circle(3.0)
```

`Option<T>` and `Result<T, E>` are themselves sum types (`{ Some(T), None }` / `{ Ok(T), Err(E) }`).

### Match

`match` is an expression; every arm yields the match's value (or all arms diverge). Patterns are the
(unqualified) variants of the scrutinee (binding any payload positionally), integer and character
values and inclusive ranges (`min..=max`), or exact string literals. **`match` must be exhaustive** —
cover every variant or integer value domain, or end with a `_` wildcard; a missing variant,
uncovered integer range, or string/`char` match without `_` is a compile error.

```align
area := match s {
  Circle(r)  => 3.14159 * r * r,
  Rect(w, h) => w * h,
}
```

Several variants or values may share one arm with an **or-pattern** — `A | B | ...` or `1 | 2 | 5..=10`,
matching if the scrutinee matches any of them. An or-pattern on variants lists bare variant names and
**binds nothing** (a payload variant may appear; its payload is simply not bound). Use it for "match the
shape, not the data"; when you need a binding, write separate arms. Or-patterns count toward exhaustiveness
like any other arm, so they can partition all the variants with no `_`:

```align
warm := match signal {
  Red | Yellow => true,
  Green | Off  => false,
}
```

`match` also supports integer and `char` values, inclusive ranges (`min..=max`), exact string
literals, and literal or-patterns. Integer matches must cover the full type domain or end with `_`;
`char`, `str`, and `string` matches require a `_` wildcard. String patterns have no range form, use
decoded byte equality (including embedded NUL), and borrow one once-evaluated scrutinee without a
clone or allocation:

```align
category := match b {
  33..=126 | 161..=172 => 1,
  0..=32               => 2,
  173                  => 3,
  _                    => 4,
}

verb_id := match verb {
  "build" | "check" => 1,
  "run"             => 2,
  _                 => 0,
}
```

`match` also works on `Option` / `Result`; `else`-unwrap and `?` are the ergonomic shorthands for the
common unwrap / propagate cases.

When the scrutinee is a stable place whose complete root/path pair has a direct shared or exclusive
borrow fact — either the borrowed parameter itself or a checked struct-field path below it — `match`
performs a read-only projection. A descendant field's borrow fact does not promote an owning parent
or a mixed-provenance local. The selected payload must be a Copy scalar/view (including `resource_ref<R>`), `string`, `buffer`, `writer`, `command`, an ordinary
dynamic scalar/AoS-record array, or a finite acyclic struct, `Option`, `Result`, or user sum whose
reachable leaves recursively have those forms. The array element must satisfy the same closed
grammar. Fixed and specialized arrays, tuples, other collections, owned resources, other opaque handles, and
other unsupported Move shapes keep the ordinary borrowed-place diagnostic. The match reads the tag
in place and binds an admitted active payload as a caller-owned borrow projection. The binding retains the payload's static type for field
and method checking, but it receives no independent `Drop` or cleanup bit, does not move or null the
source, and does not make a hidden aggregate copy. Copy fields can be read, and an owned `string`
field can be passed to a `str` consumer without moving it; that owned string leaf may use the existing
`.clone()` operation to create an owned copy. Aggregate and nested-sum clone operations are not part
of this capability. A borrowed arm binding is not a stable place for a nested borrowed `match`; that
use is rejected and never falls back to consuming extraction from the outer source. Returning,
storing, capturing, sending, or consuming the whole non-Copy/Move payload is rejected by the ordinary
borrowed-place diagnostics; existing Copy/view matching retains its
current result behavior. Views derived from the payload follow the existing inferred owner-generation
and region rules. A free-standing or otherwise owning scrutinee keeps the existing consuming match
behavior.

R82 shared-carrier completion is implemented in the consolidated R77–R83
provider branch. [Plan 56](docs/impl/56-r77-r83-composition-plan.md) adds only
`process.user_namespace` to the existing recursively admitted borrowed-payload
grammar. Stable optional and record-contained shared matches retain the source
owner; the existing explicit `inherit_namespace` call owns its native duplicate.
No owner extraction, exclusive indexed borrow, new handle family or native
operation is added.

Stable `buffer` and `writer` fields, including nested fields and checked borrowed
match projections, support their existing non-consuming receivers: buffer
`.bytes()`/`.len()` and writer `.write(...)`/`.flush()`. The original owner keeps
the handle and its only cleanup; byte views retain that owner’s generation and
lifetime. Plain field assignment still moves, and exclusive partial-Move-field
arguments remain excluded. [Request 61’s contract](docs/impl/37-borrowed-buffer-writer-plan.md) owns receiver validation and closure.

Buffer growth (`append_filled`, `append`, and scalar `put_*`) also accepts a
stable field path rooted in a mutable owned local or a `borrow mut` complete
record. The parent retains sole cleanup. Receiver and arguments are evaluated
once; terminating arguments perform no growth. Shared roots, borrowed match
payloads and arbitrary exclusive partial-field calls remain rejected. Growth
ends earlier buffer views from the complete owner, including sibling buffer
views; fresh views and independently backed slice fields remain usable.

For 1.0, exclusive owned-subrecord borrowing (R132) and exclusive borrowing of
matched owned sum payloads (R142) are deliberate language restrictions, not
queued implementation work. Existing complete-owner borrows, direct owning-field
extraction and admitted buffer/writer operations retain their rules. The
[settled disposition](docs/open-questions.md#borrow-safe-sum-and-dynamic-aggregate-projection--settled-2026-08-18-extended-2026-08-19-and-2026-08-31)
records the rationale and reopening condition.


Ordinary indexing of an admitted `array<str>` or AoS array of Copy records with any admitted
region-bearing Copy field, including direct or nested `str` and `slice<T>` fields, keeps
those same owner-generation and input/arena roots through direct, field, and borrowed-projection
bases. Returned views and views retained into a `borrow mut` destination cannot outlive those roots.
If the index expression terminates, no bounds action or result is formed.

Ordinary indexing of `array<string>`, `[string; N]`, or `slice<string>` returns a non-consuming `str` view of the selected owned
string. Receiver and index keep the existing evaluation, termination, and hard bounds semantics;
the array remains the sole element owner, and the view carries the complete source generation and
contained region roots. No clone, allocation, cleanup bit, source null, or ownership transfer is
created; `.clone()` remains the explicit path to an owned result. Other whole Move elements remain
unavailable as ordinary values.

An explicit shared-`borrow` call may take one indexed Move element from an admitted ordinary
fixed/dynamic array or slice. Whole fixed elements accept constant or runtime indices under
plan165; an indexed Move field of a fixed AoS record array still requires an integer-literal index,
such as `inspect(rows[0].field)`. The selected direct, imported, or function-value target's
corresponding parameter must be `borrow`, and the base must be a stable local,
borrowed/projection binding, or struct-field path. The complete array root is reserved from the
once-only index evaluation through every later call argument and the call action: an operation that
might move, drop, replace, transfer, or mutably borrow an overlapping root is rejected, while
unrelated mutation remains valid. MIR performs the existing bounds check at the indexed argument's
source position only after the index falls through, retains no pointer while later arguments
evaluate, and forms the element pointer only after every later argument falls through and the root
is revalidated. A terminating index forms no guard, descriptor, later argument, pointer, or call; a
terminating later argument forms no pointer or call. The callee receives a pointer to caller-owned
element storage.
No element value, cleanup bit, allocation, or ownership transfer is created. A returned view or one
retained through an existing `borrow mut` destination summary remains rooted in the array generation
and contained region roots. By-value Move-element indexing, temporary-array bases, nested indexed
bases, and element `borrow mut` remain rejected.

`rows[index].path.values.len()` observes an ordinary dynamic array field of an
indexed fixed/dynamic AoS record array or record slice as `i64`. The nonempty
field path and stable base follow the shared-call place rules; both constant and
runtime indices are admitted. The complete parent is reserved before the once-only
index evaluation, then signed bounds are checked before the field header is read.
A terminating index performs no read. No owner or view is produced, no allocation
or cleanup occurs, and the scalar may outlive the parent. This does not admit
ordinary Move-field values, slice conversion, indexed writes or exclusive field
borrows; shared calls retain their fixed-field literal-index restriction.

`rows[row].path.values[index]` also reads an independent Copy element from such
an ordinary dynamic scalar or AoS record array field. The result contains only
closed inline data: numeric, bool, char, unit, RNG, valid numeric vector/mask
leaves and records, tuples, fixed arrays or sum carriers containing those leaves.
Every payload participates; views, pointers, callables, tasks and owners do not
qualify. Existing collection formation rules still apply. The parent reservation
covers both once-only indices: outer signed bounds precede the selected header,
then the inner expression, inner signed bounds and element load. Outer failure
suppresses the inner expression; termination at either index suppresses later
actions. The copied value may outlive the parent without allocation or transfer.
An independent Copy record may be followed directly by its ordinary field path,
as in `rows[row].values[index].position.x`; the complete Copy read evaluates
once before field projection.
This adds no array-header value, slice, pipeline, write or exclusive-borrow
permission. Shared calls and temporary/nested-index outer bases retain their
existing restrictions. Plan205 owns the exact independent-data graph and proof.

An explicit `rows[row].path.values[start..end]` forms a read-only `slice<T>`
into an existing fixed or ordinary dynamic scalar/AoS-record array field. T must
satisfy the same complete independent-Copy graph, including at length zero.
The outer parent is a stable fixed/dynamic AoS record array or record slice;
existing formation and call-place restrictions remain. The outer index and
signed bounds precede both range operands; start and end then evaluate once in
order before the signed range check. Omitted bounds use zero and field length.
No element copy, allocation, ownership transfer or additional Drop occurs.
The view retains the parent and selected backing through bounds and retained
uses, including helpers, carriers and captures. Owning backing retirement ends
it; replacing a fixed inline Copy parent preserves its address and updates the
observed contents. Byte writes still invalidate previously validated text.
An empty indexed field retains its parent lifetime and still checks the outer
index. The resulting slice supports existing readers and pipelines but grants
no write authority. Implicit field coercions, direct field pipelines without a
range, temporary/nested-index outer parents and exclusive indexed-field access
remain excluded. Plan242 owns the exact producer and validation boundaries.

### Loop

`loop` is the one sequential-control construct: it repeats its block until a `break` executes.
Like `if` / `match` / `arena`, it is an expression — `break expr` ends the loop and `expr` becomes
the loop's value (a bare `break` yields `()`). Every `break` in one loop must carry the same type,
exactly like `match` arms. A `loop` containing no `break` diverges (a server's accept loop): it
never yields, and like a `match` whose arms all diverge it satisfies any expected type.

```align
mut total := 0
mut buf := buffer(4096)
n_read := loop {
  n := r.read(buf)?
  if n == 0 { break total }
  total = total + n
}
```

Use pipelines (`map` / `where` / `reduce`) for collection traversal and `loop` for sequential
control: reading until EOF, retrying with backoff, driving a protocol or reaching convergence.
There is no separate `for`, `while` or counting-loop syntax. An indexed collection walk can be
written with `loop`; the proposed warning that recommends a pipeline is not implemented (§16).

Rules:

- `break` binds to the innermost enclosing `loop`, and must appear lexically inside one in the
  same function. A lambda body is its own function — `break` cannot cross it.
- A `break` lexically inside an `arena {}` or `task_group {}` **nested in the loop** is rejected
  today (unwinding the scoped region on the break edge is a separate slice). Restructure so the
  region ends before the `break`.
- There is no `continue` and no labeled break. Skip-to-next-iteration is an `if` around the rest
  of the body; a nested loop needing a two-level exit is a function waiting to be extracted.
- `?` and `return` inside a loop behave as everywhere else: they exit the **function**, not the
  loop. `break` is the only loop exit.
- Loop-carried state lives in `mut` locals declared before the loop. Locals declared inside the
  body are per-iteration — they drop at the end of each pass. A `break` value therefore must not
  borrow from a per-iteration local (the block-value escape rule applies); moving an owned
  per-iteration value out through `break` is fine.
- **Recursion is not iteration.** Functions may recurse (a parser, a tree walk), but Align
  guarantees no tail-call optimization — scope-end drops and `?` make tail position fragile — so
  a recursive "loop" costs stack proportional to the trip count. Iteration is the pipeline for
  data and `loop` for control, never recursion. (Rationale: `design-notes.md`.)

### print and Value Display

`print(x)` is the builtin output primitive: it writes one value and a newline to stdout. It
accepts **primitive values only** — integers, floats, `bool`, `char`, `str`/`string`. Printing an
aggregate (struct / tuple / array / sum value) is a compile error: compose text explicitly with a
template string (§13) or a `builder` (§12). Automatic aggregate formatting would add a recursive
traversal not expressed at the call site.

The display of each printable type is a language contract — identical in every build and on every
target, and shared by `print` and template-string interpolation:

```text
integers     decimal, - sign for negatives
floats       shortest round-trip decimal (1.0 prints as 1.0; reparsing yields the same bits)
bool         true / false
char         the character itself (UTF-8)
str/string   the bytes verbatim (no quotes, no escaping)
```

`print` is Impure (it is I/O — effect inference, §11).

### Primitive Types

```text
bool

i8 i16 i32 i64
u8 u16 u32 u64

f32 f64

char
```

### Integer Literals

Integers are written in decimal, or with a base prefix: `0x` (hex), `0o` (octal), `0b` (binary). A
literal is the same value whatever the base, with its width inferred from context like any literal.
A `_` may separate digits for readability (in any base). When no context constrains it, an integer
literal defaults to `i64` and a float literal to `f64` — the default is deliberate and visible here
because it affects observable behavior (overflow width, float precision); annotate to pick another
width.

A *value* literal whose value provably does not fit the type it is given by context (`x: u8 := 300`,
an argument, a field initializer, an array element, a return value) is a **compile error**, not a
silent wrap: when both the value and the type are known at compile time, wrapping it would be hidden
data corruption ("nothing hidden"). This is a static check on literals only — runtime arithmetic
overflow still wraps by the rule below — and it is symmetric with rejecting a negative literal given
an unsigned type. Write the value in range, or convert the bit pattern explicitly with `as`
(`0xFFFFFFFF as i32`). A negated literal is checked at its effective value, so `-128` is a valid `i8`
though the positive `128` is not. (A too-wide literal in a `match` *pattern* is a separate case: it
truncates to the scrutinee's type by the defined wrap rule, since a pattern is a comparison, not a
stored value.)

```align
mask := 0xFF_FF            // hex, = 65535
flags := 0b1010            // binary
perm := 0o755              // octal
big := 1_000_000           // decimal with separators
```

### Integer Overflow

Integer arithmetic does **not** produce undefined behavior on overflow. The default is two's-complement wrap (identical across all builds, no branching).

```text
default      wrap (defined, zero-cost, does not block SIMD)
explicit op  checked_*(-> Option) / saturating_* / wrapping_*
development  overflow-checked build + lint for bug detection (semantics unchanged)
```

The reason is to commit fully to "predictably fast." Behavior is the same across all builds and does not break vectorization of hot loops. Where safety is needed, use the explicit ops.

Arithmetic errors other than overflow, such as division by zero, are handled separately; they are never silent and always produce an error — a runtime division/remainder by zero aborts (and a constant one is a compile error). The one signed division that could overflow, `INT_MIN / -1`, is not an exception to this: it **wraps** to `INT_MIN` (and `INT_MIN % -1` yields `0`), consistent with the defined two's-complement overflow above; only division by zero aborts.

Unary negation `-x` is a **signed** operation: applying it to an unsigned type (e.g. a `-5` literal given an unsigned type by context, `x: u32 := -5`) is a **compile error**, not a silent wrap — a negative value cannot have an unsigned type. Convert explicitly (`(-5) as u32`) if the wrapped bit pattern is actually wanted. (This is distinct from unsigned *subtraction* `a - b`, which is ordinary defined two's-complement wrap.)

### Float Semantics

Floats are **IEEE 754** (`f32`/`f64`) and float arithmetic is total: `x / 0.0` is `±inf`,
`0.0 / 0.0` is NaN, overflow rounds to `±inf`, and NaN propagates through arithmetic. No float
operation aborts — the mirror image of the integer rules above, for the same reason: defined,
zero-cost semantics that never block vectorization (a per-lane guard would). Scalar `%` on floats
is IEEE remainder (`frem`), unguarded, like its vector form (§9).

Comparison follows IEEE: NaN compares unequal to everything **including itself** (`x == x` is
`false` iff `x` is NaN), and `<` / `<=` / `>` / `>=` are all `false` when either side is NaN. The
`min`/`max` reducers' NaN policy is specified with the reducers (§8). Only conversion leaves pure
IEEE behavior: `as` saturates and maps NaN to `0` (next section).

The elementary family `exp`, `exp2`, `log`, `log2`, and `log10` is available as
zero-argument methods on `f32`, `f64`, and the corresponding `vec2/4/8/16`
types. Scalar and vector forms lower to the matching LLVM intrinsic; vector
semantics are lane-wise. These functions make no ULP, scalar/vector bit-
identity, or cross-target bit-identity promise. LLVM versions, target math
libraries, vector widths, and targets may differ in their last result bits and
NaN payloads. Every function is total and never aborts. The usual result
classes are fixed: exponentials map ±0 to +1, +∞ to +∞ and -∞ to +0;
logarithms map +1 to +0, ±0 to -∞, +∞ to +∞, and negative nonzero values to
NaN; NaN inputs produce NaN.

`expm1()` and `log1p()` are also zero-argument methods on these scalar and
vector float types, returning the exact receiver type. They compute exp(x)-1
and log(1+x) without first rounding exp(x) or 1+x to the receiver format. Both
preserve signed zero and map NaN to NaN. `expm1` maps +∞ to +∞ and -∞ to -1;
positive overflow is +∞. `log1p` maps +∞ to +∞, -1 to -∞ and values below -1
(including -∞) to NaN. Tiny results may be subnormal or signed zero according
to target underflow behavior. Both are Pure Copy operations with no Align
allocation and never abort. The same absence of a global ULP or bit-identity
promise applies. They call width-exact native `expm1f`/`expm1` and
`log1pf`/`log1p`; LLVM has no corresponding intrinsic. Vector lowering emits
one scalar call per lane in ascending order and `explain-opt` reports that
compiler fallback. No `logp1` alias is provided. [Plan234](docs/impl/234-cancellation-sensitive-math.md)
owns the exact native identity and inspection contract.

`sin()` and `cos()` take no arguments on the same scalar/vector float types.
`y.atan2(x)` takes exactly one argument with the same type as `y`, including
vector lane count, and returns that type. Angles are radians; `atan2` accounts
for the quadrant of `(x,y)` without first dividing y by x. The receiver is
evaluated before its argument, each once; there is no implicit broadcast or
width conversion. These are Pure Copy operations without Align allocation.
Scalar and vector forms lower to the corresponding LLVM intrinsic, retaining
lane-wise vector semantics. The target owns argument reduction and may
scalarize vectors or combine sin/cos. Lowering adds no fast-math flags. No
global ULP bound, correct-rounding or scalar/vector/cross-target bit identity
is promised.

All three are total. `sin` preserves signed zero; `cos` maps both zeros to +1;
both map infinities and NaNs to NaN. Finite sin/cos results lie in [-1,1]. For
`atan2`, either NaN gives NaN. A zero y gives signed zero when x has positive
sign (including +0/+∞), and signed pi when x has negative sign (including
-0/-∞). Nonzero finite y with either zero x gives signed pi/2. Finite nonzero
y with +∞ x gives signed zero, and with -∞ x gives signed pi. Infinite y with
finite x gives signed pi/2; both infinite give signed pi/4 for positive x or
signed 3pi/4 for negative x. Result sign follows y. Pi multiples use the
receiver-width target rounding; NaN payload/sign/quieting remain unspecified.
[Plan235](docs/impl/235-trigonometric-math.md) owns exact native identities, combined-helper ABI and
inspection rules; `explain-opt` reports these operations using the existing
three-state visibility contract.

Floating-point evaluation is ordered and uncontracted by default. A lexical block may explicitly
relinquish either guarantee:

```align
sum := float(reassoc) { xs.sum() }
dot := float(reassoc, contract) { xs.dot(ys) }
fused := float(contract) { a * b + c }
```

`float(reassoc) { ... }` permits f32/f64 additions, subtractions, and multiplications written in
the block to be reassociated, including array-pipeline `sum`/`dot` and fixed-vector `sum`,
`sum_where`, and `dot` accumulation. `float(contract) { ... }`
permits a multiply and its consuming add/subtract, when both are in the scope, to become one fused
operation. The options are independent; nested scopes add permissions within one function body.
Every named or inline function body starts strict, so relaxing arithmetic in a lambda requires its
own visible inner scope; calling it does not copy the caller's mode. A scope grants permission to its
operations; it is not an optimizer barrier for reassociation. Independently reassociable operations
may combine after inlining, while a strict participant prevents that rewrite. Contraction is selected
earlier: Align turns a direct multiply/add-subtract pair into explicit FMA only when both operations
carry `contract`. It never emits LLVM's consumer-controlled raw `contract` flag, so an add inside a
scope cannot absorb a strict multiply supplied through a local, load, call, or later inlining. The
scope is otherwise an ordinary block expression: it has the block's value and does not change
evaluation order, effects, ownership, errors, allocation, cleanup, or control flow.

Relaxed results remain defined IEEE floating values, including for NaN and infinity, but their
rounding, signed-zero result, and NaN payload may differ where the named reassociation or contraction
allows it. Reassociation may also vary after equally permitted operations meet through inlining;
contraction does not arise merely from later inlining. No accuracy or
cross-target bit-identity promise applies to permitted expressions. `nnan`, `ninf`,
`nsz`, reciprocal, approximate-function, and bundled `fast` modes do not exist. Outside a `float`
scope, existing result bits remain unchanged. The exact contract and serialization rules are in
`docs/impl/77-float-relaxation-scope-plan.md`.

### Numeric Conversion

There is **no implicit numeric coercion** — not even widening. A value changes type only through the explicit `as` operator, so every conversion is visible in source ("nothing hidden"):

```align
a: i32 := 300
b: i64 := a as i64        // widen — explicit, never implicit
n := b as i32             // narrow — defined two's-complement truncation
x := 3.9 as i32           // float → int — truncates toward zero
f := a as f32             // int → float
code := 'A' as i32        // char → its code point (a u32); int as char goes the other way
```

`as` is the language's **only** conversion, and applies only between the numeric primitives (`i8..u64`, `f32`/`f64`) and `char`. It is **zero-UB by design**, matching the overflow model above:

```text
int → int      truncate / sign- or zero-extend (defined wrap; sign from the source)
int → float    exact where representable, else nearest
float → float  widen / narrow
float → int    truncate toward zero, SATURATING (out-of-range clamps to MIN/MAX, NaN → 0)
char ↔ int     the Unicode code point (a u32); char never converts directly to/from a float
```

`bool` does not participate (use `if`); there is no conversion to or from struct, string, or other composite types.

### Bitwise and Shift Operators

Integers support the bitwise operators `&` `|` `^` and unary `~` (complement), and the shifts `<<` /
`>>`. They are **integer-only** — `bool` uses the logical `&&` / `||` / `!`, and there is no implicit
coercion, so the shift amount shares the value's type (`x << (n as i32)` to mix widths).

```align
flags := 0x1 | 0x4         // set bits
masked := flags & 0x6      // test bits
toggled := flags ^ 0x2     // flip a bit
high := value >> 8         // arithmetic shift on a signed value, logical on unsigned
inv := ~mask               // complement
```

Precedence follows the Go model: `<<` `>>` `&` bind like `*`, and `|` `^` like `+` — so **every
bitwise/shift operator binds tighter than a comparison** (`a & b == c` is `(a & b) == c`, avoiding
the classic C footgun). A shift amount is taken **modulo the value's bit width** (defined and
zero-cost — the same "no UB, predictable" stance as the overflow-wrap rule above; a constant shift
≥ the width is a lint), and `>>` is arithmetic (sign-extending) on a signed value, logical
(zero-filling) on an unsigned one. The higher-level `bitset` type (large bit sets, SIMD-friendly) is
a separate `core` type built on these.

The logical `&&` / `||` **short-circuit**: the right operand is evaluated only when the left does not
already decide the result (`a && b` skips `b` when `a` is false; `a || b` skips `b` when `a` is
true). This is what makes a guard like `i < xs.len() && xs[i] > 0` safe — the bounds-checked index
`xs[i]` is never evaluated when `i` is out of range. (The bitwise `&` / `|` are unconditional — they
always evaluate both integer operands; only the logical operators are lazy.)

### Equality and Ordering

`==` / `!=` are defined for **scalars and strings only**: numbers, `bool`, `char`, and
`str`/`string` (byte equality; a `str` and a `string` with the same bytes are equal). There is
**no structural equality** — comparing structs, tuples, arrays/slices, or sum values with `==` is
a compile error. A struct comparison is written out field by field (the cost stays visible); a
sum value is tested with `match` (one way: `match` = variants, `if` = conditions); arrays are
compared element-wise as a pipeline. So `==` is always a flat comparison — string bytes are the
one visible-length case — never a hidden recursive walk, and generic `Eq` (§ Generics) stays
exactly the scalar hierarchy it declares.

Ordering (`<` `<=` `>` `>=`) follows the same shape: defined for numbers, `char`, and — the same
one visible-length case — `str`/`string`, whose order is **byte-lexicographic** (for valid UTF-8
this equals Unicode scalar order). It is deterministic and locale-free; dictionary/locale
collation is a library concern (`pkg`), never the operator. A `sort_by_key` key is an `Ord`
value: a number, a `char`, a borrowed `str`, or an owned `string`. Each key is evaluated once
in surviving input order and remains live until comparisons finish. Owned string keys use
the ordinary returned cleanup bit; independently owned bytes are dropped exactly once after
sorting. Comparison scratch contains
only borrowed headers; sorting makes no implicit byte clone. The materializing terminal adds
one transient owner-header column for owned string keys (plan 134).
Aggregates have no order, exactly as they have no `==`.

Direct `.sort()` accepts Copy `Ord` elements: numbers, `char` and `str`.
`sort_by_key` and `sort_by` accept primitive Copy elements and `str`.
Both additionally accept already-formed records without explicit `align(N)`
whose complete inline graph is independent Copy data: numeric/bool/char/RNG
fields and existing nested records, fixed arrays, tuples and Option/Result/sum
carriers of such data. Every variant and zero-length element type is checked;
views, callables, pointers, resources and Move fields are excluded. Existing
field and collection formation restrictions still apply (plans220/221).
All return an owned array spine. Record values copy completely into AoS storage;
`str` elements retain their byte owners, with no implicit clone or byte ownership
transfer. Source and stage-capture content lifetimes remain attached where present,
so local text views cannot escape or survive owner invalidation. Existing
conservative source-generation loans remain: replacing, moving or reallocating
a bound source array can invalidate a live borrowed-text result even when its
copied bytes are static. Owned `string` elements and other aggregate roots remain
unsupported. `sort` does not accept record elements.
`source.sort_by(cmp)` takes one existing named or inline callable with two by-value
element arguments and a `bool` result; `cmp(a, b)` means a precedes b. Existing
Copy captures and imported callables are supported. Key-only and comparator-only
captures remain live through sorting but are not stored in the result (plans208/221).

The operator and builtin-bound paths compare owned `string` values through a non-consuming,
zero-cost `str` borrow. Mixed `string`/`str` operands use the same path; comparison neither moves
nor allocates.

### Optional

```align
Option<User>
```

There is no null.

```align
user := find_user(id) else {
  return Error.NotFound
}
```

### Result

```align
Result<T, E>
```

```align
data := fs.read_file(path)?
user: User := json.decode(data)?
```

`?` is Result-only. The error type `E` is any sum type (or scalar) — a domain may define its own
error enum and use `Result<T, MyError>`. `?` requires the *same* `E` (there is no implicit error
conversion — that would be hidden); to change the error type, convert it explicitly with
`result.map_err(f)` (`f: fn(E) -> E'`), then `?`:

```align
v := inner().map_err(to_error)?
```

`else` — the unwrap-with-fallback form (§ Optional) — works on a `Result` too: `v := f() else
fallback` yields the `Ok` value, or evaluates the fallback and **discards the error value**. The
discard is deliberate and visible — this form says "the reason does not matter here" — and it
still counts as handling (the unhandled-`Result` error never fires on it). `else` binds no error
variable; needing the error *is* the signal to `match`. So each intent has exactly one form, for
`Option` and `Result` alike: **`?` propagates, `else` falls back, `match` inspects.**

`Error` is the canonical builtin error sum type — universal categories plus a generic code:

```align
Error { NotFound, Invalid, Denied, Timeout, Code(i32) }
```

Construct it with `Error.NotFound` / `Error.Code(c)`, discriminate it with `match`, and at `main` it
becomes the process exit code (`Code(c)` → `c`, a category → a small distinct code). `error(c)` is
syntax sugar for `core.Error.Code(c)` and therefore always constructs the builtin even in a module
that declares a local `Error`. `Timeout` is the category for a run/transport deadline (a
`std.process` `run` that overran its `timeout_ns`, or — once shipped — a `std.http`/`std.net` I/O
timeout); it is produced only by an explicit timeout site, never inferred from an errno. The standard fallible operations (`fs.read_file`, `json.decode`,
…) return `Result<T, Error>`.

The compiler-provided nominal aliases form this closed table:

| Bare alias | Explicit builtin spelling | Availability of the explicit spelling |
|---|---|---|
| `Error` | `core.Error` | language-syntactic core; always in scope and requires no import |
| `argon2_params` | `crypto.argon2_params` | requires `import std.crypto` |
| `rs256_private_key` | `crypto.rs256_private_key` | requires `import std.crypto` |
| `rs256_public_key` | `crypto.rs256_public_key` | requires `import std.crypto` |
| `es256_private_key` | `crypto.es256_private_key` | requires `import std.crypto` |
| `es256_public_key` | `crypto.es256_public_key` | requires `import std.crypto` |
| `ed25519_private_key` | `crypto.ed25519_private_key` | requires `import std.crypto` |
| `ed25519_public_key` | `crypto.ed25519_public_key` | requires `import std.crypto` |
| `regex_match` | `regex.regex_match` | requires `import std.regex` |

A non-entry module may declare a local type with any bare alias in this table. Inside that module
the bare name denotes the local type; in a module without such a declaration the bare alias still
denotes the builtin. The explicit spelling always denotes the builtin. A `std` explicit spelling
counts as a use of its required import for the unused-import lint; `core.Error` is part of the
always-in-scope syntactic core, and `import core` is neither required nor valid. Importers name the
local type by its ordinary qualified module path, for example `pkg.db.Error`. The entry module
cannot declare any table member because its unmangled type namespace is also the builtin namespace.
This is type namespacing, not value shadowing.

A fallible entry point — `fn main() -> Result<(), E>` — requires `E` to be the builtin `Error`; the
exit-code mapping above is defined only for it. A user-defined error enum at that position is a
compile error; propagate it with `map_err(to_error)?` to convert to `Error` at the boundary.

The complete entry signature is closed. A no-argument `main` returns only `()`, exact `i32`, or
`Result<(), Error>`. `main(args: array<str>)` returns exactly `Result<(), Error>`. Unit and Result
forms use a generated C `main` wrapper returning `i32`; Unit maps to exit 0 and Result uses the
mapping above. The exact-i32 no-argument form is the C entry directly. Every other return or
parameter shape is a compile error rather than a non-C-ABI external `main`.

Before an argv main begins, every native argument, including `args[0]`, must be valid UTF-8.
Empty arguments are valid; accepted bytes are preserved. Invalid text reports `Error.Invalid`
(`error: code 2` on stderr) and exits with 2 before the argument-array allocation or any Align
body execution. The array owns its header buffer; text views borrow process-lifetime argv bytes.
No-argument main forms do not inspect argv.

**Context is structured, not free-form.** To attach context to an error — where it occurred, what
failed — give the error variant a payload that *carries that data*: a position, a code, a name.
There is no free-form string-chaining (`anyhow`-style `.with_context("…")`); the structured payload
is the context, which keeps errors data-oriented and machine-inspectable.

```align
Pos        { line: i32, col: i32 }
ParseError { BadToken(Pos), Eof }      // a parse error carries its position

fn parse(src: str) -> Result<Ast, ParseError> = …
```

### Tuple

An anonymous, positional product type `(T, U, ...)` — the companion of the keyword-less
named struct (a named struct for a domain type, a tuple for an ad-hoc "several things"
result). A function returns multiple values by returning a tuple; there is no separate
multiple-return mechanism.

```align
fn divmod(a: i32, b: i32) -> (i32, i32) = (a / b, a % b)

t := divmod(17, 5)        // a tuple value
(q, r) := t               // destructure; `_` ignores an element
first := t.0              // positional access: `t.0`, `t.1`, ...
```

`()` is unit and `(e)` is just grouping, so a tuple has arity ≥ 2. A tuple's ownership is
derived from its elements (Move if any element is Move; a tuple of views is region-tied to
their sources) — the same rule as a struct, no new ownership concept.

Existing flat tuples also compose with `Option`, either `Result` payload, user sum
payloads, ordinary record fields, and Align function-value parameters/returns.
They retain element order, inferred source lifetimes, and exactly-once recursive
Drop without an implicit allocation or clone. This does not widen tuple elements,
collection elements, boxes, globals, or the native ABI. A shared borrowed Move
tuple payload remains outside the borrowed-sum projection grammar.

### Generics

A function may take **type parameters** in `<...>` — `fn f<T>(...)`. Each distinct use is compiled
to a concrete copy (**monomorphization**): there is one specialized instance per set of concrete
type arguments, so generic code costs nothing at run time and a type parameter behaves exactly like
the type it is instantiated with (a Move `T` moves; a Copy `T` copies).

```align
fn id<T>(x: T) -> T = x
fn pick<T>(a: T, b: T) -> T = a

n := id(5)                 // T = i32
p := pick(point, origin)   // T = Point
```

Type arguments are **inferred** — from the arguments, or from the expected type propagated to the
call (the binding annotation). There is no turbofish (`f<T>(x)` at a call); when a type cannot be
inferred, annotate the binding. A bare type parameter is **opaque**: it is passed, returned, and
stored by value, but it has no operations of its own — `x + x` on a bare `T` is a compile error,
because nothing says `T` is a number.

To use a type parameter in operations, give it a **builtin bound** — `fn f<T: Bound>`:

```align
fn add<T: Num>(a: T, b: T) -> T = a + b               // Num → arithmetic
fn max<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }   // Ord → comparison
fn same<T: Eq>(a: T, b: T) -> bool = a == b           // Eq  → equality
```

The bounds are a small fixed hierarchy — **`Num` ⊃ `Ord` ⊃ `Eq`**: `Num` grants arithmetic,
ordering, and equality (the numeric types); `Ord` grants ordering and equality (numbers, `char`,
and `str`/`string` — byte-lexicographic, § Equality and Ordering); `Eq` grants equality (numbers,
`char`, `bool`, `str`/`string`). A type argument that does not
satisfy a parameter's bound is a compile error at the call. There are **no user-defined
trait-style bounds** — deliberately, for AI-friendliness and *one way*.

`RegionPlain` and `SoaPlain` are the two separate closed structural bounds. Neither is part of the
numeric hierarchy or grants arithmetic/equality operations. `RegionPlain` admits recursively plain
values for region-backed construction. `SoaPlain` is narrower: it admits exactly a nonempty struct
whose fields are primitive integer/float/`bool`/`char` scalars or `str`, and grants only symbolic
`soa<T>` formation at a generic boundary.

Concrete `string` and `str` both satisfy `Eq` and `Ord`; an owned value is borrowed, not moved, by
the comparison inside a monomorphized function.

A type parameter may also appear **nested** in an `Option<T>` / `Result<T, E>`, in a parameter or
return position — generic combinators like `fn unwrap_or<T>(o: Option<T>, d: T) -> T` or
`fn ok<T>(x: T) -> Result<T, Error>`:

```align
fn unwrap_or<T>(o: Option<T>, fallback: T) -> T = o else fallback
```

**Structs and sum types may be generic too** — `Pair<T> { a: T, b: T }`, `Opt<T> { Some(T), None }`
— and are monomorphized per concrete instantiation like generic functions. The type arguments are
inferred (no turbofish): from a struct literal's field values, or from a variant's payload; the
concrete form is also written as a type — `Pair<i32>` — for a parameter or annotation.

```align
Pair<T> { a: T, b: T }
Opt<T>  { Some(T), None }

p := Pair { a: 1, b: 2 }          // Pair<i32>, inferred from the fields
o := Opt.Some(7)                  // Opt<i32>, inferred from the payload
fn sum(q: Pair<i32>) -> i32 = q.a + q.b
```

Type parameters compose through the ordinary package types that use them. Inside a generic
function, `T` may appear under `Option`, `Result`, `array`, `slice`, or an application of a
top-level generic struct, sum, or resource definition:

```align
fn collect<P, R: RegionPlain>(
  q: Query<P, R>,
  p: P,
  out: region,
) -> Result<array<R>, Error>
```

`RegionPlain` is a closed builtin structural bound, not a user-defined trait. It admits recursively
plain scalars/views/structs for region-backed construction and rejects resources, independently
owned fields, raw/function values, and builders. Nested applications remain symbolic while the
template is checked, then are fully substituted and monomorphized before Move/escape analysis and
MIR. This adds no runtime dictionary, reflection, turbofish, or definition nested inside a
function, and does not make a concrete container element legal when that container otherwise
rejects it.

`soa<T>` may likewise remain symbolic only as `soa<R>` inside a template that declares
`R: SoaPlain`. A public template interface preserves that canonical symbolic application and bound
for separate compilation. Concrete substitution must satisfy the ordinary `soa<T>` field rule and
happens before Move/escape analysis and emitted HIR/MIR; no abstract SoA or runtime type test
survives monomorphization.

After substitution, a struct field may be Copy or recursively Move when its finite, non-recursive
Drop plan is known. Move fields participate in the aggregate's one-owner cleanup bit and allocation
mode; an unsupported container element remains illegal merely because it appears behind a generic
field. A no-payload variant (`Opt.None`) has nothing to infer its type from, so it needs a
payload-bearing sibling to fix the type at construction.

---

## 6. Memory Model

### 6.1 Default

```text
no GC
value-type centric
heap is explicit
arena is standard
unsafe is isolated
```

### 6.2 Value

```align
p := Point{x: 1, y: 2}
```

Small structs are treated as values.

Copying large values is a lint target.

### 6.3 Move

Owning types are move by default.

```align
data := fs.read_file(path)?
other := data

print(data) // compile error
```

Explicit clone.

```align
other := data.clone()
```

Value-carrying control flow preserves two independent facts. The inferred **region** is a
conservative lifetime bound used to reject escapes. An owned value also carries an internal
path-local **cleanup bit**: set for individually owned storage, clear for arena-owned, moved, or
uninitialized storage. A control-flow join selects that bit on the same edge that selects the value;
it is not recomputed from the joined region.

| Value form | Result region | Owned move / drop behavior |
|---|---|---|
| `{ ...; value }` | The trailing value's region. | Moves the trailing owned value and forwards its cleanup bit; the moved source is cleared. |
| `if c { a } else { b }` | The shorter of the continuing arms' regions. | Each arm stores its value and cleanup bit into the join; only the selected pair reaches the consumer. |
| `match x { ... }` | The shortest region among the continuing arm values. | An owning scrutinee transfers a selected Move payload and clears its source; a borrowed-place scrutinee binds a read-only projection with no independent cleanup bit. Each selected arm forwards its result bit under the existing join rules. |
| `opt else fallback` | The shorter of the `Some`/`Ok` payload and fallback regions. | `Some`/`Ok` moves the payload and clears the container; the fallback moves normally. Their bits join with the value. |
| `result?` | The `Ok` payload's region. | `Ok` moves the payload and its bit, clearing the input; `Err` drops live individually owned locals, closes regions, and returns early. |
| `loop { ... break v }` | `Static` — every accepted `break` value obeys the return-escape rule, so the loop value never borrows a per-iteration (or enclosing-arena) local. | Each `break` moves its value and forwards its cleanup bit; per-iteration owned locals are dropped at the back edge and at every `break`, with the moved-out break value nulled first. |

The table is exhaustive for value-carrying control syntax except `task_group`, whose trailing-value
transfer is specified in the ownership-bit paragraph below and in §11. Adding another form requires
choosing both columns and adding the corresponding regression cells.

A consuming `if` result may move an already-bound owned local from either arm.
Only the selected source is cleared; the unselected source retains its ordinary cleanup.
A later use after a possible move is rejected. Replacement evaluates and captures the
new value first, clears its selected source, then drops the still-live old destination
before installing the new value. This preserves conditional and direct self-assignment.
A borrowed `if` result does not consume either bound source.

A by-value function argument is an ownership transfer for a Move type. Only a free-standing owned
value may cross that boundary: the callee owns and drops it. An arena-owned value remains tied to
the caller's arena and cannot be passed by value; pass a non-owning slice/view instead. This rule
applies recursively to tuples, structs, and sum-type payloads. A call evaluates all arguments before
transferring them, so an early exit while evaluating a later argument leaves every earlier owned
member under caller cleanup. Synthesized calls obey the same boundary: `Result.map_err` cannot pass
an arena-owned Move error to its mapper. Pipeline functions cannot receive a Move source element
by value or produce a Move element until the pipeline has explicit per-iteration cleanup; project
or produce a Copy or borrowed value instead. `reduce` and materializing `scan` require a Copy
accumulator until per-iteration transfer and every error cleanup path are explicit. `map_err`
forwards the selected `Ok`/`Err` allocation bit with its rebuilt result, retains a fresh receiver
while the mapper expression is evaluated, and includes mapper-capture borrows in the result region.
A Move value leaving a value-carrying scope such as `task_group` transfers the trailing local's
ownership bit and clears that inner source before the outer return or call takes ownership.

A function may explicitly borrow a value instead of taking ownership:

```align
fn inspect(borrow c: Conn) -> i64
fn advance(borrow mut rows: Rows) -> Option<Row>
```

Shared `borrow` applies to a stable bound Copy or Move place. Copy already passes without consuming
ownership, but an explicit shared borrow also prevents a potentially large aggregate copy and is
the typed ABI for producer-generated callbacks. It does not make a temporary addressable. `borrow`
leaves the argument owned by the caller. The callee cannot move, replace, or drop it; a view returned
from the call is inferred to borrow the exact caller-side owner generation. `borrow mut`
accepts a writable Move or Copy place and has exclusive access for the call. Replacing an owned
value ends its displaced storage generation; an unknown mutation retains conservative invalidation.
A Copy view header does not own the allocation it addresses: a proven descriptor rebind or element
write leaves that allocation live, and an older alias keeps its captured descriptor while
observing writes to the shared backing. The compiler retains old element-owner dependencies unless
it proves that every observed element, including every field of an aggregate element,
was overwritten on every returning path. This is required
for a Copy state aggregate whose field mutation must update the caller rather than a discarded
copy. A returned view follows the post-call destination fact. Parameter modes are part of
named-function and function-value signatures, while
lifetime roots remain inferred — there are no written lifetime parameters. A concrete function
value retains inferred return-borrow and return-region parameter/capture sets. Target-relative
capture roots travel with the selected closure environment; assignment/control-flow joins
conservatively union parameter roots without reinterpreting another target's capture slots. An
unresolved higher-order parameter conservatively names every compatible
input, including embedded provenance in a by-value Move aggregate/dependent resource. The call
captures that provenance before moving/nulling the source and transfers it to the result; this does
not permit a callee to return a bare view of an owner it destroys. For every `borrow mut` input,
every other argument mode (`ByValue`, `Borrow`, `BorrowMut`, and `Out`) is checked. Direct place
overlap or recursively carried provenance rooted in the owner's old generation rejects the call,
including a Copy view, `resource_ref`, dependent resource, or either of two distinct holder
aggregates;
invalidation may not deliver a dangling peer argument to the callee. This is a structural
provenance check, never a package/type-name exception.

Stable sibling record fields may supply shared and exclusive arguments together when both their
field paths and addressed backing are proved disjoint. A common containing root alone does not
make them alias, and distinct field names alone do not prove independent backing: copied slice
headers can still address the same storage. Same-field, ancestor/descendant, and unknown-backing
conflicts remain errors. Mutation or replacement of one field preserves observations of proved
independent sibling storage. Plan 65 owns the exact path and backing contract.

Ordinary function boundaries restrict non-owning views (`slice<T>` and SoA).
Views passed by value, captured by a closure, or returned from a function are
read-only, including view leaves inside records, sums and collections. A top-level
view parameter declared `borrow mut` or `out` requires writable backing and may
write its elements. That permission does not extend to views stored inside those
elements. Owning arguments and results retain authority over their owned storage;
passing an owned container does not grant authority over its embedded views.
Access through a read-only outer view remains read-only through all projections.
These restrictions belong to each descriptor: returning a view does not make the
caller's original owner or writable alias read-only.

A mutable view argument keeps its caller authority when the callee is proved not
to rebind its descriptor. A replaced or possibly replaced view returns read-only.
Element writes alone do not rebind a descriptor. An ordinary returned view is
read-only even when its source parameter was mutable; write through the caller's
owner or pass the selected view as an explicit mutable argument. `mut` on a local
binding does not grant access to otherwise read-only storage.

Validated text and codec readers must remain valid whenever a function publishes
them, through a return value or mutable output, including early and `Err` returns.
The caller tracks their backing bytes. A later write invalidates the readers;
validating new contents never revives an older reader. Calls, callbacks, and
separate compilation obey the same rules. Plan 240 records the boundary and its
consumer evidence; allocation, copying, ownership and Drop are unchanged.

A borrowed pointee remains caller-owned and receives no callee function-exit cleanup. If
`borrow mut` replaces an owned value, however, the old value's ordinary Drop plan runs before the
store and the caller's path-local cleanup bit is updated to the replacement's bit. The unchanged
pointee is never dropped by the callee.

`borrow`, `out`, and `resource` are contextual rather than reserved words. Parameter lookahead
recognizes `borrow name: T`, `borrow mut name: T`, and `out name: T` as modes, while `borrow: T` and
`out: region` use those words as parameter names. At item position, only
`resource Name = path` starts a resource declaration; dotted intrinsic paths such as
`resource.borrow` parse normally.

Mutation whose root is an explicit `borrow mut` parameter remains Pure if the function performs no
other Impure operation. It is an exclusive input effect, like mutating an owned local/builder, not
mutation of hidden captured state. Alias checking makes the root unique at the call. Unsafe, FFI,
I/O, and database work remain Impure regardless of parameter mode.

One aggregate value uses one path-local cleanup bit. Its owned members must therefore use one
allocation mode: all free-standing or all arena-owned. Mixing the two in one tuple, struct, sum
value, or owned array is a compile error; keep them separate or construct every owned member in the
same mode. Replacing an owned field or element must preserve the aggregate's mode. A stable
writable record field path supports same-type replacement for every already-admitted owning field
with a complete Drop plan, including owned arrays and nested Move records. The RHS is evaluated
and retained first, its selected moved sources are cleared, the old live destination is dropped
once, and the replacement is stored. Siblings and the enclosing owner's lifetime are preserved;
there is no implicit clone or allocation. This does not admit new field types or generalize
replacement through an indexed array-element field, whose existing placement gates still apply.
Borrowed fields do not affect this rule.
A one-owner aggregate may forward a heap/arena path-dependent runtime bit,
but its owned fields or elements cannot be mutated until the mode is definite. Direct Move-struct
and fixed-array bindings retain every completed field owner until initialization succeeds.

A bound owning record permits moving any complete direct owning field whose existing type has a
valid recursive Drop plan: `value := owner.field`. The selected value inherits the parent's
path-local cleanup bit, and only that field is cleared to its exact typed zero. Other fields,
including descendants of an unmoved sibling, remain readable. Reusing the moved field or moving
the partially moved parent is an error; refilling a previously moved field is not supported.
The transfer introduces no allocation or clone. Allocated backing keeps its generation and
existing aliases follow its new release owner; inline backing is materialized at the destination
and aliases of the consumed source expire. Contained views retain their original dependencies.
Borrowed roots cannot be consumed. Deeper `owner.inner.field` and indexed Move-element extraction
remain outside this direct-field rule. See Plan192.

A call returning an owning record can also transfer a complete direct owning field:
`make().field` evaluates as `{ owner := make(); owner.field }`. For a fallible call,
`read()?.field` propagates the error before extraction. The receiver is evaluated once.
The same direct-field storage and cleanup rules apply. The temporary owns its
remaining fields through ordinary local cleanup. The field must be known to need Drop
where the expression is checked. Bind the record explicitly to read a Copy or view field.

A mutable owning record, or an existing whole-record exclusive parameter, permits
`owner.field[index] = value` through a finite ordinary record path when the field is
`array<T>` and T is an integer, float, bool, char, or borrowed `str`. Evaluate the index
and RHS once, then read the current field header, check bounds, and store one Copy
element. Completed replacement during either operand selects the new backing; a
terminating operand performs no final write. The store allocates nothing and leaves
ownership, length and sibling fields intact. A stored `str` must outlive the selected
backing and retains its source dependency through existing aliases and caller
summaries; the same rule applies to fixed-array fields. Sequential local aliases may
observe writes under the existing call/task conflict rules. Slice fields, owning
element replacement and partial exclusive field calls retain their existing limits.
See Plan194.

Tagged values use the same ownership rule recursively. `Option<T>`, `Result<T,E>`, and user sum
variants may carry any finite, non-recursive type whose Drop plan is known. The enclosing value is
Move when any possible live payload is Move. Drop tests the active tag and drops only that payload;
construction moves the payload and clears its source; an owning-place `match`, `else`, and `?` move a
selected payload out and clear the container, while an admitted borrowed-place `match` reads it in
place without clearing the source. An `Ok` success path does not allocate merely because its
error type owns strings. This supports structured owned errors and
`Result<Option<MoveOutput>, MoveError>` without a second error model. It does not imply arbitrary
arrays of Move elements; collection element layout/drop remains a separate explicit capability.

Every recursively Move function return carries its selected path-local cleanup bit as part of the
internal direct/indirect/module ABI. The caller stores that bit beside the returned value. Return
region/borrow summaries describe lifetime provenance only: they cannot reconstruct whether, for
example, the selected `Result` path returned arena-owned `Ok` data or an individually owned `Err`.

### 6.4 Arena

```align
arena {
  data := fs.read_file(path)?
  users: array<User> := json.decode(data)?
  process(users)?
}
```

Allocations inside an arena are freed all at once when the block ends.

A view inside an arena cannot escape the arena.

An arena may bind its allocation capability when ordinary functions need to construct into that
exact region:

```align
fn collect(input: slice<User>, out: region) -> array<User>

arena out {
  value := collect(input, out)
  use(value)
}
```

`region` is a Copy, non-owning, scope-bound capability created only by `arena name {}`. It cannot be
returned, stored in an aggregate, captured by or otherwise sent to any parallel worker (`spawn` or
`par_map`), or passed through FFI. Sending a function value also sends its complete reachable
capture environment: moves, control-flow joins, nested closures, and direct or indirect helpers
cannot hide a region from this check. An unavailable callable target or environment fails closed;
a named or lifted noncapturing function has an empty environment and remains Send. This non-Send
rule is independent of inferred purity: sequential closures and pipelines may capture a region when the ordinary lexical region rule permits it. A value allocated through it
has that exact inferred arena region and cannot outlive the lexical arena block. Anonymous
`arena {}` and named `arena out {}` are the same ownership mechanism; the latter only makes the
allocation destination passable. There is no allocator trait or ambient caller-arena lookup.

### 6.5 Heap

```align
p := heap.new(User{id: 1})
```

In ordinary code there is no manual free.

Raw allocation is only in unsafe.

`raw.try_alloc(size: i64) -> Result<raw, Error>` is the fallible unsafe
alternative. Negative or target-unrepresentable sizes return `Error.Invalid`;
zero returns `Ok(raw.null())` without allocating. A positive size attempts one
malloc-family allocation; refusal returns `Error.Code(12)` without abort or
retry. Success exposes uninitialized bytes, aligned like `raw.alloc` (at least
eight bytes on supported 64-bit targets). The caller must release the pointer
exactly once with `raw.free` or transfer a positive, non-null result to a matching
resource. No residency, over-alignment or automatic pointee cleanup is promised.
Existing `raw.alloc` behavior is unchanged.

`raw` composes through Option, both Result positions, concrete/generic sum
payloads, flat tuple elements and ordinary record fields. It remains Copy and
Static: copying, replacing, discarding or returning these carriers never frees
the pointee or grants lifetime, non-null, aliasing or access authority. Mixed
owners/views retain their own cleanup/lifetimes. Naked raw collections, boxes,
task results, JSON and foreign carrier signatures remain outside this extension.

```align
unsafe {
  p := raw.alloc(size)
  raw.free(p)
}
```

---

## 7. Array and Slice

### Array

```align
users: array<User>
table: [i64; 32]
```

`array<T>` is owned contiguous memory.

`array<T>.truncate(new_len: i64) -> ()` shortens a dynamic array in place. The receiver must be a
stable mutable local or an admitted exclusive whole-array/record-field place. The count must
satisfy `0 <= new_len <= old_len`; otherwise the collection-range failure occurs before any Drop
or header write. Removed owned elements are dropped exactly once in ascending index order, then
the new length is published. The retained prefix, backing pointer and allocation remain unchanged,
including when the new length is zero. There is no allocation, copy, compaction or reallocation;
work is constant for trivially dropped elements and proportional to suffix cleanup otherwise.
The operation requires exclusive whole-array access: no live overlapping view or indexed borrow
may survive it, even for a same-length call. Fixed arrays, slices and SoA are not receivers.
Unlike `xs[..n].to_array()`, truncation retains the existing owner rather than materializing a
copy. [Plan 66](docs/impl/66-array-prefix-and-text-boundary-plan.md) fixes cleanup and access order.

`[T; N]` is a fixed array: exactly `N` consecutive inline `T` values, with no heap allocation or
runtime header. The written `;` is required on the same logical line; a newline cannot replace it,
though explicit semicolons retain their existing statement-termination role. `N` is an unsuffixed
decimal integer literal in `0..=u32::MAX`, is part of the type,
and may be written anywhere a type annotation is accepted. Existing placement rules still reject
aggregates at unsupported native extern/raw boundaries. `N` is not an expression or const generic.
The element uses the same closed domain as a fixed array literal. Owned `string` elements are
admitted, as are the ordinary dynamic-array headers specified below; nested fixed arrays and
other independently owned scalar elements remain excluded.
An admitted Move record retains the existing in-place construction and recursive element-Drop rules. A literal checked against
`[T; N]` must contain exactly `N` elements; `[]` constructs `[T; 0]`.


`[string; N]` stores N owned String headers inline; only the explicit element-producing expressions
allocate. Construction evaluates each element once in source order and retains exactly one cleanup
owner for each completed element until publication, including a later `?`, return or break. Whole
moves null the complete source; Drop releases the live payloads exactly once in index order.
Whole local/field replacement evaluates the complete RHS before dropping the old owner; exact
self-replacement preserves it. Direct indexed String assignment remains unsupported.
Indexing yields borrowed `str`; ranges and slice coercion yield read-only `slice<string>`, whose
index also yields `str`. These views retain the source owner and payload lifetime, and cannot be
used after a source move, whole replacement, destruction or overlapping exclusive access. They
cannot escape a local owner. There is no implicit clone or `slice<str>` conversion. Other Move
collection consumer/capture exclusions remain. `[]` obtains its String element type from an exact
expected fixed-array or `slice<string>` context. [Plan164](docs/impl/164-fixed-owned-string-arrays.md)
fixes the lifecycle and validation boundary.

`[array<P>; N]` and `[array<Record>; N]` store existing ordinary dynamic-array headers inline.
P is an existing primitive scalar (integer, float, bool, char, str or string); Record uses the
existing AoS array representation and formation rules. The outer array is Move even at N=0,
adds no allocation, and uses the same once-only construction, partial cleanup, whole transfer,
replacement and recursive Drop rules. Stable fixed elements may be passed to an explicit shared
`borrow` parameter at constant or runtime indices; this also applies to fixed String and Move
record elements. Range/coercion may form `slice<array<P>>` or `slice<array<Record>>`; these views
support length and shared indexed calls, retain backing and payload lifetimes, and cannot survive
owner move/replacement. Ordinary owned indexing, indexed replacement/extraction, element
`borrow mut`, specialized inner arrays and `array<array<T>>` remain excluded. Existing conservative
control/producer refusals remain; [plan165](docs/impl/165-fixed-dynamic-array-elements.md) fixes the
exact supported boundary.

A struct field of type `[T; N]` is the array itself, inline in the struct layout. Reading, passing,
or returning a Copy-element array copies its complete inline value; an array of admitted owned headers or
Move records is Move, including at length zero, and follows the existing whole-owner rules. A fixed array may be rooted in a named
local, parameter, or recursively selected field place, so `table.op[i]`, `table.op[a..b]`,
`table.op.len()`, and `table.op[i] = value` on a mutable root use the ordinary checked fixed-array operations.
A slice of a field borrows the containing storage. An arbitrary temporary remains ineligible as an
index/slice place: bind it first. The exact type, layout, ownership, interface and validation
contract is [plan 73](docs/impl/73-fixed-array-field-plan.md).

`rows[row].path.fixed[index]` also accepts a fixed field whose complete type is
independent Copy data, including already-formed independent Copy record elements.
It evaluates and copies the existing complete field value before evaluating the inner
index, exactly as `fixed := rows[row].path.fixed; fixed[index]`. Outer bounds precede
inner effects; the inner signed bound uses N. The independent result can outlive parent
replacement or retirement. Chained ordinary record fields use the same snapshot.
No allocation, retained view, ownership transfer or indexed write is introduced;
views, owners, pointers and callables in the complete field remain excluded, even at N=0.
Direct indexed-field slicing and other arbitrary fixed-array expressions still require
a stable binding. [Plan232](docs/impl/232-indexed-fixed-field-values.md) owns this value composition.

A function-local array literal is fixed storage and normally infers its element type from its
elements. The empty literal `[]` is accepted only when the surrounding expression supplies one
exact element type, such as a `slice<Option>` parameter or a `slice<T>` binding annotation. It
materializes a zero-length fixed array and borrows it through the ordinary array-to-slice path;
there is no allocation and no special untyped-empty-array value. Without an expected element type,
`[]` is a compile error.

### Slice

```align
items: slice<User>
```

`slice<T>` is a view.

### Index

```align
x := xs[i]
```

`xs[i]` reads element `i` of an array / slice / owned `array<T>`. The index is bounds-checked;
an out-of-range index is a hard runtime error (abort), never a silent out-of-bounds read.

A half-open **range** `start..end` slices instead of indexing: `xs[start..end]` borrows a
sub-view of a `str` (→ `str`) or an array / slice (→ `slice<T>`) — the same backing storage, no
allocation, region-tied to the source so it cannot outlive it. Either bound may be omitted —
`xs[start..]` runs to the length, `xs[..end]` from `0`, `xs[..]` is the whole thing. The bounds
`0 <= start <= end <= len` are checked at runtime; a violation aborts like an out-of-range index.
`..` is a slicing construct only — there is no first-class range value (the language has no
counting loops; collection iteration is the array pipeline, and sequential control is `loop`, §4).

For a `str` the bounds are **byte** offsets, and because a `str` is always valid UTF-8 (§12), each
bound must also land on a UTF-8 scalar boundary — a `start`/`end` that would split a multi-byte
scalar aborts at runtime, in the same style as an out-of-range index, so the resulting `str` is never
invalid. Arbitrary byte-range work belongs on the byte view instead (`s.bytes()[a..b]`, → `bytes`),
which carries no UTF-8 obligation.

```align
head := s[0..5]        // a borrowed sub-str
rest := xs[1..]        // a slice<T> view of the tail
```

A field of a struct-array element is read directly:

```align
name := users[i].name
```

### Out Parameter

```align
fn add(out dst: slice<f32>, a: slice<f32>, b: slice<f32>) {
  dst = a + b
}
```

An `out` parameter is a writable output buffer the callee fills. `out` is both a **safety
constraint** and a **no-alias optimization**: an `out` argument must not alias any other argument
(the compiler rejects a call that passes the same backing buffer twice — compared by root buffer,
so a slice and the array it borrows, or two sub-slices of one array, are all caught), which lets the
compiler emit `noalias` on the output and vectorize the fill without a runtime overlap check.
A `borrow mut` argument follows the same rule. Nor may an owner move into a call beside a view of it.

The pipeline terminal `map_into` writes a pipeline's results straight into an `out` (or `mut`)
slice, the caller-storage counterpart of `to_array` (which allocates a fresh owned array):

```align
fn scale(src: slice<i64>, out dst: slice<i64>) {
  src.map(fn x { x * 2 }).map_into(dst)
}
```

`map_into` is a **length-preserving** materializing terminal: it stores `dst[i] = f(src[i])` in one
fused loop for `map` / field-projection stages, requires `dst.len() == src.len()` (a mismatch aborts
at runtime, like an out-of-bounds index), and yields `()`. A filtering `where` before `map_into`
(which would write a variable-length prefix) is not part of this form — filtering materializes with
`to_array`. The compiler proves `dst` is a distinct buffer from the source (the same root-buffer
no-alias rule as an `out` argument) and emits the disjoint-buffer `noalias`. This removes the need
for a runtime overlap guard; vectorization still depends on the operations, target and profile.

For a same-index transform over multiple inputs, `zip` is the lazy pipeline source:

```align
zip(a, b, c).map(fn v { v.0 + v.1 * v.2 }).map_into(dst)
```

It accepts two or more arrays/slices of Copy primitive scalars. Every runtime length is checked
equal before the loop; fixed unequal lengths are a compile error. The per-index tuple exists only
as an SSA value, never as an allocated tuple array. `map`/`where`/reducers retain their ordinary
increasing-index effect and trap rules. For `map_into`, `dst` must be disjoint from every source,
while the sources may alias each other, which is no conflict because they are only read.

---

## 8. Data Processing Core

The core of Align is array processing.

### Basic Operations

```align
scores := users.map(calc_score)
active := users.where(.active)
total := active.score.sum()
```

### Function Arguments

Every stage and reducer (`map` / `where` / `reduce` / `par_map` / `scan` / `partition` /
`any` / `all`) takes a function — either a named function, or an inline **lambda**
`fn params { body }`. Parameter types are inferred from the element type; the body is a block
whose trailing expression is its value.

```align
doubled := xs.map(fn x { x * 2 })
big     := xs.where(fn x { x > limit })   // captures `limit`
```

An inline pipeline lambda may **capture** enclosing Copy variables (`limit` above).
Captured values become extra function arguments, so capture adds no separate environment
allocation. Stored function values and spawned tasks use the representations described below.

`source.scan(init, f) -> array<A>` materializes the running state after each
surviving element, in source order; `init: A` is evaluated once and never emitted,
and `f: (A, E) -> A` runs once per survivor. Input E may be an existing Copy
record. Alongside existing Copy scalar/sum accumulators, A may be an already-formed
independent Copy record without explicit `align(N)`: its complete inline graph,
including every variant and zero-length field, must contain no views, callables,
pointers, resources or Move values. Record results use canonical AoS storage;
root tuple accumulators remain unsupported. Source and captures remain live
through the call. Independent result elements retain none of their borrows;
borrowed outputs retain their lifetimes, and every result keeps its ordinary
heap or explicit-arena allocation lifetime. No hidden clone or element move is
introduced. Detailed domain and closure: Plan223.

Pipeline construction follows written order. The receiver/source is evaluated first. Each stage
then snapshots its captured Copy values once at that stage's written position. A terminal evaluates
its explicit arguments next; therefore `reduce(init, fn ...)` and `scan(init, fn ...)` snapshot
stage captures before `init`, then evaluate `init`, then snapshot reducer captures. The fused loop
reuses those snapshots; it does not reload enclosing locals per element. A capture containing a
view remains tied to its owner, so an intervening terminal argument cannot move, replace, or drop
that owner before the callback action. If any earlier operand does not continue, no later snapshot
or pipeline callback executes. Copy is not by itself worker-sendability: when `par_map` moves staged
and terminal callables into a parallel range, every capture's complete reachable function-value
environment must exclude the non-Send `region` capability. Sequential pipelines keep the ordinary
lexical-region rule.

A field selector is shorthand for a one-field lambda — `where(.active)` is `where(fn u { u.active })`,
and `.score` projects a field out of each element.

A function is also a **first-class value**: it can be bound (`f := fn x: i32 { x * 2 }`), reassigned,
and passed to another function through a `fn(T, U) -> R`-typed parameter — a **higher-order function**.
A function value's parameter types must be written when there is no use site to infer them (a bound
or passed lambda: `fn x: i32 { … }`); a stage lambda still infers them from the element type.

```align
fn apply(f: fn(i64) -> i64, x: i64) -> i64 = f(x)
apply(fn n: i64 { n + base }, 5)   // a (capturing) closure passed as an argument
```

Function types preserve parameter modes: `fn(borrow Conn) -> i64`,
`fn(borrow mut State, Row) -> Result<(), Error>`, and `fn(out slice<u8>, str) -> ()`. Binding,
passing, joining, or indirectly calling a named function retains the exact mode and direct-call
ABI; there is no mode-erasing adapter. It also preserves inferred return-borrow/region summaries
for parameters and captured environment slots, so an indirect result cannot outlive any possible
target input, closure environment, or captured owner. Target-relative capture roots move with the
function value. The same finite provenance graph makes worker sendability transitive through a
function value's concrete target and environment captures; an unresolved target uses the
conservative all-compatible-input/environment fallback. Direct and function-value helpers publish
selected worker-transfer parameter roots, and imported declarations carry the same canonical root
set, so checking resumes against completed actual arguments at the caller. The inferred effect and
provenance summaries remain unwritten.

A stored or passed capturing function value uses a frame-local environment and may be
called only while that environment and its borrowed captures remain live. It needs no heap
allocation. Returning function values or carrying a capturing environment beyond its frame
remains unsupported; an enclosing `arena` does not make that escape legal. A literal consumed
by `spawn` (§11) instead receives a fresh environment in the task-group region, which remains
live until all tasks join. Ordinary function values retain Copy-only captures; the task's
single invocation also admits the owned inputs specified in §11.

A trusted compile-time library producer may instead require one exact named or non-capturing lifted
function and compile it into a nominal static descriptor plus a producer-owned C-ABI trampoline.
This is available only to producer identities whose package contract fixes the source signature,
effect and provenance facts, native ABI, lifetime, cleanup, validation order, and malformed-input
behavior. It forms no closure environment or ordinary function value, and application source cannot
construct the descriptor, obtain its pointer, select a native signature, or use the mechanism as
general reverse FFI. A callback invocation may expose only the package's declared invocation-scoped
views; those views cannot escape the generated trampoline or cross a `spawn`/`par_map` worker
boundary. The compiler carries this non-Send provenance through direct and indirect helpers and
fails closed when an imported or indirect transfer fact is unavailable.

### Sequential Effects and Evaluation Order

Ordinary sequential `map` / `where` / `reduce` / `scan` / `partition` / `any` / `all` callables may
be Impure. They execute in input-index order and stage order. A callable runs exactly once for each
element that reaches it; when a `where` predicate is false, no later stage or reducer runs for that
element. `any` and `all` evaluate their predicate for every surviving element rather than
short-circuiting, so observable call counts stay deterministic. An implementation may stop at the
deciding element only where no call can be observed.

Fusion may preserve this order, but effect inference restricts transformations: a call may be
reordered, erased, duplicated, speculated, or parallelized only when its inferred effect and the
specific operation make that transformation legal. Pure alone does not mean non-trapping or total.
`par_map` remains different: every callable moved into its parallel range must be Pure (§11), and
every staged or terminal capture must be transitively worker-Send through its complete callable
environment; `region` is rejected independently of effect.
`sort` and `sort_by_key` are stable. A `sort_by_key` key callable may be Impure; it runs exactly once
for each surviving element, in input-index order, before any reordering. Sorting compares the
recorded keys and never calls the key callable again.

`sort_by(cmp)` is stable when `cmp` defines a strict weak order. A terminating
inconsistent comparator still produces an initialized permutation of the input;
its sortedness is unspecified. Sequential comparators may be Impure, and their
effects propagate into enclosing parallel purity checks. Collection finishes
before comparisons. Empty and singleton inputs invoke no comparator.

The observable comparison procedure is fixed. Partition the input into consecutive
runs of at most 32 elements, left to right. In each run, visit each position from
the second onward, hold its element, and scan predecessors right to left. Call
`cmp(current, predecessor)` once per predecessor: true shifts it right; false
stops the scan. Place the current element at the resulting position. Exhausting
the run's beginning needs no extra comparison. Then merge adjacent runs at widths
32, 64, 128, and so on, left to right at each width. While both sides are nonempty,
call `cmp(right_head, left_head)` once: true selects the right, false the left.
Drain the remaining side without calls. Finish each pair before doubling width;
stop when width covers the input. Scratch copies invoke no comparator.

There are no ordered-input or boundary shortcuts for `sort_by`. It allocates no
key-decoration/owner column. Merge scratch is delayed until after insertion:
none for at most 32 elements, one element spine for larger inputs. Ordinary as-if optimization must preserve observable
calls, hard errors and divergence; Pure does not imply total/speculatable.
Only where no call can be observed may another procedure stand in, which gives the
same result for every strict weak order. For a comparator which is `<` or `>` of the two
elements that is `sort()`, with the working storage of `sort()`. Any other has at most one
scratch spine at a time. None allocates scratch for at most 32 elements.


### Core Array Functions

```text
map
par_map
where
reduce
scan
partition
group_by
sort
sort_by_key
sort_by
chunks
```

### Reductions

```text
sum
min
max
count
any
all
dot
```

`min` and `max` are **one operation with one lowering**, wherever they are spelled: the pipeline
terminal `xs.max()`, the scalar method `a.max(b)` and the vector lane reduction `v.max()` all mean
the same thing and emit the same instruction. On floats that operation is IEEE 754-2019
`minimum`/`maximum`: **NaN propagates** (a slice containing a NaN reduces to NaN) and the signed
zeros are ordered (`max(-0.0, +0.0)` is `+0.0`, `min(-0.0, +0.0)` is `-0.0`), identically on every
target and in every build. On integers it is the signed or unsigned minimum/maximum of the element
type. An empty pipeline still yields the fold identity — the element type's extreme value, `∓inf`
for a float. A hand-written `if xs[i] > best { best = xs[i] }` loop is a *different* program: an
ordered comparison, which is false for a NaN operand and therefore skips NaN elements, and which
carries no minimum/maximum semantics for the backend to widen into a reduction. Write the reducer
when you want the reduction.

### Chunk Processing

```align
users
  .chunks(1024)
  .par_map(process_chunk)
```

The unit of parallelism is basically the chunk.

---

## 9. SIMD and Vector

SIMD comes in two layers. The **fixed vector types** `vecN<T>` / `maskN<T>` below are an escape hatch
for hand-written register kernels — they are **always a fixed size** (a `Copy` register value with a
constant width). Bulk vectorization — including future scalable ISAs (SVE/RVV) — instead belongs to
the **array pipeline** (`map` / `where` / `reduce`, §8), which **never names a width**: the same
source lowers to whatever the target supports (a fixed-width loop, or scalable predicated code), so a
vector length stays a hardware detail rather than something written in source.

### Fixed Vector Types

```align
vec2<f32>
vec4<f32>
vec8<i32>
vec16<u8>
```

A vector is built from an array literal under the annotation (the annotation picks the SIMD
representation — no separate constructor), `+` `-` `*` `/` `%` operate lane-wise,
and `v[i]` reads lane `i` (a constant index). Instruction selection depends on the
target, lane type and width: an operation may use one or more vector instructions
or scalar instructions. Integer `/` and `%` carry
the same defined semantics as their scalar forms, applied per lane: a **zero divisor lane aborts**
(never a silent poison lane), and a signed `INT_MIN / -1` lane wraps to the two's-complement result.
Float `%` is the IEEE remainder (`frem`), with no guard.

Integer vectors also support lane-wise `&`, `|`, `^`, `<<`, `>>` and unary `~` for
all signed/unsigned 8/16/32/64-bit elements and all four vector widths. Binary
operands are equal vector types or one vector and its exact element scalar in
either order. Each shift count is masked modulo the element bit width, including
negative counts; signed right shift sign-extends, unsigned right shift zero-fills.
Masks and floats do not support this family; unary vector `-` and `!`, and
vector logical `&&` and `||`, remain unavailable. These operations are Pure Copy values and allocate nothing.

```align
a: vec4<f32> := [1.0, 2.0, 3.0, 4.0]
b: vec4<f32> := [10.0, 20.0, 30.0, 40.0]
c := a + b                 // elementwise addition
x := c[0]                  // lane 0
d := dot(a, b)             // reduction to a scalar
r := a.sqrt()              // elementwise float math
f := fma(a, b, c)          // fused a*b + c, one rounding per lane
```

The directly supported unary float math functions — `sqrt`, `abs`, `floor`, `ceil`, `round`,
`round_even`, `trunc` — apply lane-wise to a float vector (the same names as on a scalar float).
The elementary functions `exp`, `exp2`, `log`, `log2`, and
`log10` are also lane-wise, but not every target has a machine-vector implementation: LLVM may
scalarize them. `emit-llvm --stage optimized` exposes the exact pre-instruction-selection result,
and `explain-opt` accounts for eliminated or merged operations, retained vector form, and
scalarization at that stage; default output emphasizes actionable retained and scalarized rows,
while verbose output also shows eliminated-or-merged rows. A retained operation without a provider
warns that instruction selection may still scalarize it. Final machine SIMD is established only by
emitted-object inspection. The
element-wise `a.min(b)` / `a.max(b)` of two vectors, and `abs`, also work on integer vectors (`a.min()`
with no argument is the reduction instead). Their machine lowering is also target-dependent; `pow` (a libcall) stays
scalar-only. `fma(a, b, c)` is the fused multiply-add `a*b + c` with a single rounding (a free builtin,
float scalar or vector) — the kernel of dot products, FIR filters, and Horner-method polynomials.

`round_even()` is a zero-argument method on `f32`, `f64` and their float vectors.
It returns the same type, rounding to the nearest integral floating value with
ties to the even integer. It preserves signed zero (including `-0.5 -> -0.0`),
infinities and integral finite values. NaN remains NaN; its payload, sign and
quieting are unspecified. It never aborts or allocates. `round()` continues to
round ties away from zero. Vector semantics apply independently to every lane.

### Broadcast and lane access

A scalar operand of a vector op **broadcasts** across the lanes, on either side (the operand order is
preserved for the non-commutative ops, so `20 - a` is `[20 - a[0], …]`). Broadcast is implicit in the
operand types — a lossless splat, not a hidden allocation. The scalar's type must unify with the
element: `vec4<i32> + 2.0` is rejected.

A `slice<T>` is the bridge between array memory and a vector register. `s.load(i) -> vecN<T>` reads
`N` consecutive elements from runtime index `i` (the width and element come from the target
annotation, exactly as for a vector literal); `s.store(i, v)` writes a vector's lanes into a
**writable** (`mut` / `out`) slice at `i..i+N`. Both are bounds-checked (`0 <= i && i + N <= len`,
the ordinary range-fail path), and a fixed array is loaded/stored by passing it where a slice is
expected (the array→slice borrow — nothing hidden). Both emit the `<N x T>` access at the *element*
alignment; the `align(N)` binding form below is what promotes a provably aligned offset to an
aligned load.

`v[i]` **reads** lane `i` and `v[i] = x` **writes** it, in both cases at a compile-time-constant
index in `0..N` (a dynamic lane is rejected). The write requires a `mut` vector local; a vector is a
register value, so it lowers to an `insertelement` that re-stores the whole vector.

```align
fn kernel(data: slice<i64>, out dst: slice<i64>) -> i64 {
  v: vec4<i64> := data.load(0)   // slice → vector
  w := v + 5                     // scalar broadcast on the right
  u := 5 + v                     // ... and on the left
  m: mask4<i64> := v > 2         // a written mask annotation
  hi := select(m, w, u)
  dst.store(0, hi)               // vector → writable slice
  mut z: vec4<i64> := [1, 2, 3, 4]
  z[0] = 9                       // lane assignment
  return z[0] + hi[1]
}
```

### Array Expressions

```align
a = b + c
a = (b + c) * d - e
```

Loop-fused without creating temporary arrays.

### Mask

Comparing two vectors elementwise yields a **mask** (one bool lane per vector lane), and
`select(mask, a, b)` chooses from `a` where a mask lane is set and from `b` otherwise.
At least one data operand supplies the vector. The other may have the same vector type or its
exact scalar element type. A scalar broadcasts to every lane. All three operands evaluate
once from left to right, preserving the selected bits including floating-point signed zero and NaN payloads.

```align
m: mask4<i32> := a > b     // mask: one bool lane per comparison
hi := select(m, a, b)      // elementwise max (a where a > b, else b)
positive := select(a > 0, a, 0)
total := scores.sum_where(m)   // masked reduction
```

A mask has the type `maskN<T>` — spelled like `vecN<T>`, with the same width and element as the
vectors it compares (the type is usually inferred; name it to thread a mask through a function). A
mask is a first-class concept for SIMD / branchless / GPU.

**A mask gates structurally.** A mask is one bool lane per lane; it has no element type at the
machine level. So `select` and `sum_where` accept any mask with the **same lane count and the same
lane bit width** as the vectors it gates, whatever element type the producing comparison had —
`mask4<f32>` gates `vec4<i32>`, `vec4<u32>` and `vec4<f32>` alike, and `mask2<f64>` gates the
64-bit lane family. This is what makes the masked-index algorithms (argmax/argmin, top-k,
first/last match, index compaction) expressible with exact integer indices:

```align
m := scores > best              // mask4<f32>
best = select(m, scores, best)  // gates vec4<f32>
index = select(m, current, index)  // … and the vec4<i32> indices, same mask
```

A different lane count or a different lane width is still rejected: `mask4<f32>` gates neither
`vec2<f64>` nor `vec8<i32>`, which is exactly what the target's bit-select instruction requires.
The mask *type* is unchanged — a comparison still produces `maskN<T>` for its own `T`, and a
written annotation must name that `T`. The pipeline's `where` is the implicit
form when its suffix is safe on rejected lanes: `xs.where(p).sum()` lowers **branchless** (mask +
`select`, a masked reduction), not a per-element `if`. A general callable after `where` is guarded
instead: rejected elements never execute it, unless nobody can tell that they did.

### Memory Layout (`soa<T>`)

By default a collection is row-major (array-of-structs): `array<User>` stores each `User`
contiguously. For a large table processed field-wise, declare it column-major
(struct-of-arrays) with `soa<T>`:

```align
users: soa<User>
total := users.where(.active).pay.sum()
```

`soa<User>` stores one contiguous column per field, so a pipeline that touches only some fields
streams only those columns — better cache use and clean vectorization. The layout is **chosen
explicitly by the type** (not inferred behind your back): the choice is visible and performance is
predictable, while the field-wise lowering under the type is automatic. Crossing a byte-layout
boundary (FFI, `json`, by-value) materializes to AoS explicitly. Use `array<T>` by default; reach
for `soa<T>` on large, hot, field-wise-processed data.

**Field order within a struct is unspecified.** For a normal (non-`layout(C)`) struct the compiler
chooses the field order — it lays fields out in descending alignment to eliminate padding (so
`{ a: i8, b: i64, c: i8 }` occupies 16 bytes, not 24). Access is by name, so the reordering is
invisible in source and costs nothing; it packs hot structs tighter, which is a direct cache-density
win — the language's center of gravity. When you need a fixed, C-compatible byte layout (declaration
order, no reordering) — for FFI, `raw` memory, or any external byte-layout contract — mark the struct
`layout(C)` (see §15). That marker is the one escape hatch; everything else is the compiler's business.

Build one with `.to_soa()` (transpose a row-major struct array) or decode JSON into one:

```align
arena {
  users := rows.to_soa()                       // rows: array<User> (AoS) → soa<User> (columns)
  hot: soa<User> := json.decode(body)?         // JSON → a column-major soa<User> result
  total := hot.where(.active).pay.sum()        // streams only the active + pay columns
}
```

The column buffer is arena-allocated (the `soa` view borrows it), so both forms live inside an
`arena {}` — building once and then running several column scans amortizes the transpose. The JSON
form is the analytics win: idiomatic Rust decodes to a `Vec<User>` (AoS) and deserializes every
field, while Align produces a column-major `soa<User>` and a scan reads only the fields it touches.
(The guarantee is the **result** — a `soa<T>` laid out column-major; the decoder parses straight
into the columns, with no AoS intermediate or transpose pass.)

An owning package resource may also expose a borrowed `soa<T>` view over its own exact-length
column buffer. The resource, not an implicit arena, is then the view's lifetime root. In
particular, `pkg.db.batch<T>` uses this form only through `batch_soa<T: SoaPlain>`; moving or dropping
the batch invalidates the view. This does not add an owned `soa<T>` language value or permit
Move-fielded columns.

`json.decode` only parses the fields you declare — any other key in the input is skipped
structurally (no value conversion, no copy). To read just a few columns of a wide record, declare a
struct with only those: `soa<{ active: bool, pay: i32 }>` over a JSON object with twenty keys parses
two columns and skips the rest.

The field contract is **strict and exactly-once**: every declared field must appear exactly once in
the object — a missing declared field and a duplicate of a declared field are both `decode` errors
(`Result` `Err`, not a silent last-wins). Undeclared keys are the only thing skipped. This is the one
error model again: a malformed or unexpected shape surfaces as a value, never a silent partial decode.
The rows of an array are held to it one by one, whatever the keys of the rows before.

Grouped aggregation reads as a column pipeline too:

```align
totals := orders.group_by(.customer).sum(.amount)   // (array<Customer>, array<Amount>)
```

`group_by(.key).sum(.value)` yields two parallel arrays — the distinct keys and their per-key sums —
not a hash map. Align reads the two columns sequentially into a primitive-key aggregate.
An **integer** key over a `soa` runs as a
primitive-key open-addressing aggregate, and when the keys fall in a tight range it skips hashing
entirely through direct-index accumulation. A **string** key is
**interned** to a dense id once, then aggregated by id — yielding `(array<str>, array<Acc>)` whose key
views borrow the source. This works both over an AoS `array<Struct>` (the key + value read from one
strided record) and over a `soa<Struct>` **str key column** (the key column and value column read as
two separate contiguous columns). The surface is identical either way (`group_by(.key).sum(.value)`);
the layout picks the runtime path. (First cut: an `i64` or `str` key over a `soa`, or a `str` key over
an `array<Struct>`, with an `i64` value and `sum`/`min`/`max`/`count`.)

A bound `soa<R>` also supports `rows.group_by(.key).agg(sum(.v), min(.v), max(.v), count())`.
It groups once per row and updates the requested aggregates in argument order.
The first owned column holds the distinct `str` or `i64` keys. Each following
owned `array<i64>` holds the corresponding aggregate. String key bytes borrow
the source and groups appear in first-occurrence order. Integer key order is
unspecified. Empty input produces empty columns. Sums wrap on overflow.

For a one-field scan, `soa<User>` stores the selected field contiguously. An AoS scan instead
steps over complete rows and can load cache lines containing unused fields. The benefit depends
on row size, access pattern and reuse; [the benchmark records](bench/README.md) give measured
comparisons. *(Status: a borrowed `soa<T>` of a
primitive-scalar struct is implemented — field-column projection `ps.field`, mixed-width columns
(each padded to its alignment), a column-spanning `rs.where(.active).pay.sum()`,
`.to_soa()` construction (transpose an `array<Struct>`, arena-allocated),
and decode-direct-to-`soa` (`s: soa<User> := json.decode(d)?`, parsed straight into columns) all
work, feeding the normal pipeline. A projected column is an ordinary `slice<FieldTy>`, so it
**windows** like any slice — `s.pay[a..b].sum()` scans rows `a..b` of one column. A field of one
element is **writable in place** through a `mut` view — `s[i].pay = v` stores one column (the write
counterpart of the `s[i].pay` read, the soa analogue of AoS `arr[i].pay = v`); a **whole element** is
replaceable too — `s[i] = value` scatters a struct value's fields into their columns (the write
counterpart of the `s[i]` gather / AoS `arr[i] = value`), for plain-data structs. A struct may also
carry **`str` columns** — a `str` field lands in a 16-byte `{ptr,len}` view column, whether decoded
(`json.decode`, the views borrowing the JSON input) or transposed (`.to_soa()`, the views borrowing
the source array), so a str-bearing `soa` is region-tied to that borrow (it cannot escape it) while
primitive columns still scan and reduce as usual. A `mut` view also permits `s[i].name = v` and
whole-row replacement with `str` fields; every stored view must outlive the destination storage.
The store copies the view descriptor, never its bytes.
Owned/nested columns and a multi-column `soa_slice<T>` sub-view (`s[a..b]` over every column)
remain outside this surface.)*

### Over-alignment (`align(N)`)

A struct may declare an over-alignment with `align(N)` (a power of two), for SIMD / GPU / DMA /
page-aligned zero-copy interop:

```align
align(64) CacheLine {       // 64-byte aligned storage
  a: i64, b: i64, c: i64, d: i64
}

align(4096) Page { data: i64 }   // page-aligned
```

The attribute only ever *over*-aligns — it is the max of `N` and the type's natural alignment, so it
can never under-align. It changes the value's **storage alignment**, not its bytes or semantics.

The type's **size** is rounded up to `N` as well (`round_up(size, align)` — exactly as C does), so a
fixed array `[align(64) S]` has a tight, over-aligned element **stride**: from a `64`-aligned base,
each element stays on a `64`-byte boundary. (This is the general rule — an array element's stride is
always `round_up(element_size, element_align)` — made visible: `align(N)` is the only case that
raises it above the natural size.)

The same prefix over-aligns a **scalar array binding** — the aligned-vector-load enabler:

```align
align(64) data := [1, 2, 3, 4, 5, 6, 7, 8]   // storage on a 64-byte boundary
v: vec4<i64> := data[..].load(0)             // an aligned vector load
```

Here `align(N)` is a property of the *binding's storage*, not of a type (a scalar has no room for a
declared alignment), so it is written on the `:=`. It applies to a fixed array of a **numeric**
scalar (int/float) — the element a vector load can target (`int` covers every byte-buffer / DMA
case, `u8..u64`). A vector load of a whole borrow of such a binding is emitted as an *aligned* load
whenever the address is provably an `N`-multiple (from the `N`-aligned base, e.g. `load(0)`); any
other offset stays a plain element-aligned load — the alignment is never over-stated (that would be
undefined behavior).

---

## 10. Branch and Hot Path

`if` exists.

But in bulk data processing, branches are not the center.

```align
active := users.where(.active)
total := active.score.sum()
```

The failure path of Result is made easy to treat as a cold path.

```align
data := fs.read_file(path)?
json := json.parse(data)?
```

---

## 11. Parallelism

### Philosophy

thread / mutex are not the normal way.

The basis is data parallelism.

```align
scores := users.par_map(calc_score)
```

### Side Effect Rule

A function passed to `par_map` cannot modify external mutable state.

Forbidden example.

```align
mut total := 0

users.par_map(fn u {
  total = total + u.score
})
```

Use reduce instead.

```align
total := users.reduce(0, fn acc, u {
  acc + u.score
})
```

### Task Group

I/O concurrency uses `task_group` — a **structured** scope (like `arena {}`): the tasks it
spawns cannot outlive it, and the scope joins them at its end. An early exit also joins first,
before releasing any frame-owned or enclosing-arena storage captured by a task.

The similarity to `arena` is the visible lifetime boundary, not general allocation permission.
The task-group region stores only spawned closure environments and task result slots. Ordinary
owned values created in the block keep their normal individual ownership; operations that require
arena allocation, including `heap.new`, still require an explicit nested `arena {}`.

```align
import std.fs

fn main() {
  task_group {
    a := spawn(fn { fs.exists("a.txt") })   // a separate task; the `fn { }` makes the
    b := spawn(fn { fs.exists("b.txt") })   // "runs as a separate task" visible
    wait()                                   // join all tasks
    print(a.get())                           // extract a result after its group joined
    print(a.get())                           // Copy results may be read again
    print(b.get())
  }
}
```

`spawn` takes a **lambda** (the separate work), not a bare call — the task boundary is visible
in the source (*Nothing hidden*), and it is the same lambda mechanism as `map`/`reduce`/`par_map`
rather than a second, special-cased one (*One way*). It returns a `Task<R>` handle; `wait()?` is
the single error boundary (it joins every task and propagates the lowest-spawn-index `Err`), and `a.get()`
reads a task's result after the join.

A fully initialized task becomes eligible for worker execution before `spawn` returns, including
when it is the only task. The caller continues independently; finite worker availability does not
promise immediate execution or bounded start latency. `wait` also participates in executing its
own pending tasks so nested groups can complete without an idle worker. Arbitrary user-created
cross-task blocking cycles have no progress guarantee.

For a fallible group, `get()` requires control to have passed through a successful `wait()` that
covers the current task generation. The Result may be handled immediately or first kept in a bare
local, copied/reassigned, passed through a block tail, `map_err`, or value-producing
`if`/`match`/`else`/`loop`; the success proof survives only when every reachable value predecessor
has the same group, proof epoch, Wait id, and covered task generation. `?`, an exhaustive Result `match`, or Result `else`
then resolves that exact Wait. Every earlier Wait Result for the same drained task generation must
also be proved successful: ignoring or delaying a failed first Wait and handling a later empty
Wait cannot authorize an uninitialized result slot. An Err invalidates every Task and Wait proof
it covered. Every `spawn` advances the current task generation and stales old Wait proofs; when an
earlier Wait remains unresolved it also invalidates the covered Tasks. After success, one later
successful Wait can reauthorize both old and new Task handles. An unrelated overwrite clears the
local proof. Calls, returns, closure captures, imported values, and aggregate
reconstruction do not transport the proof. Passing a Copy Result does not erase the caller's
original local, but no callee result acquires its provenance.
A later `wait()` with no pending task cannot undo a completion already established for that
generation, so leaving that later Result unhandled does not make initialized slots unreadable.
Loop analysis carries fallthrough state through a fixed point before joining reachable `break`
states; an unresolved or failed Wait from an earlier iteration therefore cannot disappear at a
later break.

Each `Task<R>` is a Move handle whose compiler-only origin names the `task_group` and task
generation that spawned it.
Local moves, reassignment, block tails, and value-producing control flow preserve that origin;
calls, returns, captures, imports, and aggregate reconstruction do not transport it. `get()` checks
the originating group, not merely the innermost active group. Entering a nested group preserves
outer group facts: an inner `wait()` cannot authorize an outer Task, while handling an outer
fallible Wait Result inside the inner group updates the outer group's success fact. Task result R is self-contained data: primitive Int/Float/Bool/Char/Unit,
string, buffer, file, ordinary dynamic scalar arrays, AoS record arrays, records, tuples or sums.
Every reachable field and payload participates, including inactive variants and zero-length
array elements. Their complete already-formed graphs may compose independent Copy data and
owned string/buffer/array storage and file ownership through records, tuples, sums, Option/Result and fixed arrays.
Views, raw pointers, callables, boxes, task/region/resource handles, native handles other than file, and inline cycles reject;
dynamic array headers may break recursive layout cycles. Root fixed arrays, vectors/masks, RNG,
Option and arbitrary Result remain excluded. A task may instead return `Result<R, Error>` through
the same successful-wait boundary. Ordinary field/payload formation restrictions still apply.
For Copy R, `get()` copies R and may repeat without consuming the Task handle. For Move R, it
consumes the handle and transfers R exactly once without cloning its storage. The result may
outlive the worker, group, captures and surrounding arena; worker-local arena owners cannot escape.
After joining every task, group exit drops each initialized, untaken owned result in spawn order,
including after errors and across multiple waits, before releasing group storage. A taken value
follows ordinary ownership and Drop. Slots honor target layout and existing source alignment.
[Plan228](docs/impl/228-task-owned-results.md) owns the complete transfer and cleanup contract.
Leaving a nested group removes proofs that name that group, including proof on its block result;
handling that Result outside cannot authorize an enclosing Task. Proofs for still-active outer
groups remain.

Unlike a `par_map` lambda (which must be Pure), a spawned task **may** be impure — that is the
point: it performs I/O. Copy captures are value snapshots. A copied view descriptor still
shares backing, so a task may read that backing but cannot modify it or access it exclusively.
The caller cannot modify, invalidate or release overlapping captured backing until the covering
join completes. Protection belongs to the group even when its Task handle is discarded; an inner
wait cannot end an outer group's protection. Completing a fallible wait ends this storage
protection on both Ok and Err, independently of result-slot success authorization. Existing borrow
invalidation rules still apply to owner moves. Fresh task-local storage remains writable, and
copies containing no borrowed backing are independent. These rules include transitive helper and
callback calls. By-value capture also requires worker-sendability: a `region` capability is
rejected before the spawned environment is published.

A literal consumed by `spawn` may also move an already-formed owning local whose complete
value graph is self-contained task data or `file`. Direct Option/Result capture roots are allowed;
ordinary result-root restrictions and bare owned fixed-array capture exclusions still apply. All captures are evaluated in first-use order before
ownership transfers and work is published. The worker receives ordinary owning parameters and may
mutate or return them. The caller's old owner and aliases into its backing expire at this boundary,
including aliases captured by the same task in either capture order. Borrowed parameters,
arena-owned storage and non-transferable native/resource owners cannot move into a task.
The worker drops unreturned inputs on every ordinary exit; returned inputs follow the existing
owned-result lifecycle. Moving a file preserves its descriptor identity without reopening or
duplicating it. Ordinary stored closures and repeated pipeline callbacks keep Copy-only captures;
there is no exclusive-borrow capture. [Plan259](docs/impl/259-task-owned-captures.md) owns this boundary.

A spawned lambda *escapes* (it outlives the `spawn` call, running later on the task), so it is
lowered directly to a task target and an environment holding its captured values, without a
reusable owning function value. A pipeline lambda never escapes and is inlined. The compiler's escape analysis chooses
the representation. Non-escaping pipeline captures need no separate environment allocation;
spawned tasks retain their captures in an environment **owned by the `task_group` scope**.
The environment is a region allocation, like an `arena {}` allocation, and is freed when that
visible scope ends.

async/await is not in the initial specification; structured `task_group` is the one concurrency
model for I/O.

---

## 12. String

### Types

```text
str      // read-only view
string   // owned string
bytes    // read-only byte view
buffer   // mutable byte buffer
builder  // append-oriented writer
```

A `str` (and an owned `string`) is **always valid UTF-8** — that is a type invariant, so every
operation that produces a `str` preserves it (a range slice that would split a scalar aborts, §7).
The byte types `bytes` / `buffer` carry **no** UTF-8 obligation and are where arbitrary-byte work
lives (`s.bytes()` views a `str`'s bytes without the invariant).

`s.parse_i64() -> Result<i64, Error>` parses the entire input as ASCII
`[+-]?[0-9]+`. One optional leading sign, leading zeros and signed zero are
accepted. Whitespace is rejected; trimming is explicit. Empty/sign-only input,
non-ASCII digits, embedded NUL, separators, radix prefixes, fractions, exponents,
and values outside the inclusive i64 range return `Err(Error.Invalid)` without
wrapping or aborting. The receiver is evaluated once and borrowed, including an
owned `string`; the Copy result retains no view. The operation is Pure, performs
no heap allocation or input copy, and does not use locale state.

`s.is_char_boundary(index: i64) -> bool` queries a UTF-8 byte boundary without
allocation. It returns false for negative indices or indices greater than the byte
length, true at zero and the end, and otherwise tests that the byte is not a
continuation byte (`(byte & 0xc0) != 0x80`). Endpoints and invalid indices do not
load bytes. Owned `string` receivers are borrowed as usual. The receiver must
remain live and valid through index evaluation; a bool result retains no view.
The operation is Pure and has no fallible result or bounds trap. Ordinary
`s[a..b]` keeps its range and UTF-8 boundary traps.

`text.split(separator: str) -> array<str>` splits at non-overlapping literal
UTF-8 matches from left to right, keeping empty fields. An empty separator
matches every Unicode scalar boundary, including both ends. Splitting empty
text with an empty separator yields two empty fields. The result owns one
allocation of field headers and borrows the receiver's bytes. The separator
is borrowed through the call. Both operands may be owned strings.

`text.find_any(chars: str) -> Option<i64>` returns the first UTF-8 byte
offset in `text` at which a Unicode scalar from `chars` occurs. Empty text,
an empty set or no match yields `None`. Set order and repetitions do not
affect the result. Matching is exact, including U+0000. Both operands are
borrowed through the call, evaluated once in source order. The result retains
neither operand. The operation is Pure and performs no heap allocation.

`starts_with` and `ends_with` compare bounded bytes without forming an interior
string slice: an empty needle matches and a longer needle does not. They allocate
nothing and compare at most the needle's byte length; no particular libc call or
SIMD speedup is promised.

A `str` **literal** is a `{ptr, len}` view of bytes placed in the program's read-only data section
(rodata) — shared, never copied, process-lifetime (`Static`). The same mechanism backs an aggregate
`slice<T>` constant (§3 Constants): its elements are one rodata table and the constant is a borrowed
view of it, so a top-level array constant is a `slice<T>`, exactly as a string literal is a `str`.

### Binary decode and encode

Binary formats (GGUF headers, `alignpack`/`alignidx`, any packed record) are read from a `bytes`
view and written into a growable `buffer` with **bounds-checked, endian-explicit** scalar
operations. Endianness is **never implicit**: every multi-byte read/write names its byte order with
a `_le` / `_be` suffix, so a format's byte order is visible in the source (Nothing hidden). Single
bytes (`u8` / `i8`) carry no suffix.

```align
// decode — read a scalar from a `bytes` (slice<u8>) view at a byte offset
h := fs.read_bytes_view("model.gguf")?     // bytes
magic  := h.u32_le(0)                       // u32, little-endian
count  := h.u64_le(8)                       // u64
tag    := h.u8(4)                           // u8 (no endian suffix)
weight := h.f32_le(off)                     // f32 (reads its bits, reinterprets)

// encode — append a scalar to a growable `buffer` (grows in place; needs a `mut` binding)
mut out := buffer(0)
out.put_u32_le(magic)
out.put_u64_be(count)
out.put_f32_le(weight)
out.append(payload)                         // copy a raw bytes/str blob in
out.append_filled(4096, 0 as u8)            // extend by 4096 repeated bytes, one growth
data := out.bytes()                         // view the accumulated bytes
```

The read/write scalar set is `u8`, `i8`, and — with an explicit `_le` / `_be` — `u16`/`i16`,
`u32`/`i32`, `u64`/`i64`, `f32`, `f64`. A read is `bytes.<scalar>(off)` and its encode dual is
`buffer.put_<scalar>(v)`; `buffer.append(data)` writes a raw `bytes` / `str` blob and
`buffer.append_filled(length, value)` extends the published window by `length` repeated bytes in
one growth. The value handed
to `put_*` must match the writer's scalar type exactly (no silent coercion). An **out-of-range**
read (`off < 0`, or `off + width > len`) **aborts** — the same fail-closed policy as `slice[i]`, so
a parser checks `.len()` before reading, exactly as it checks a slice's length before indexing. A
read returns a Copy scalar (it never carries the view's region), so it composes freely; the
`bytes`/`buffer` themselves stay borrowed (never consumed).

Writable `slice<u8>` views also support in-place binary stores and bulk writes. The declarations
are `set_u8(offset: i64, value: u8) -> ()`, `set_i8(offset: i64, value: i8) -> ()`, and
`set_S_E(offset: i64, value: S) -> ()`, where `S` is `u16`, `i16`, `u32`, `i32`, `u64`, `i64`,
`f32`, or `f64` and `E` is `le` or `be`. Each store checks the entire width before writing any byte;
an invalid range aborts. `fill(value: u8) -> ()` fills the current slice. Its multi-byte siblings
`fill_S_E(value: S) -> ()` repeat the exact scalar bits in the named order and require a slice
length divisible by the scalar width, checked before any write. Empty slices are valid; there is
no separate `fill_u8` alias.

`slice<u8>.copy_from(source: slice<u8>) -> ()` borrows the source and copies into an equal-length
destination. A length mismatch aborts before writing. Ordinary alias checking must prove
independent backing; overlapping or unknown backing is rejected, including same-owner subslices.
All these operations require writable backing, allocate nothing, and preserve length, capacity
and ownership. A `mut` header cannot turn shared or string-derived backing writable. Receiver and
arguments evaluate once in source order, with ordinary access/lifetime and in-memory-write effects.
Exact declarations and validation rules are in plan 65.

Naturally aligned native-order binary data may instead be viewed without a
conversion loop:

```align
values: slice<f32> := h.view_le() else { return Error.Invalid }
raw: slice<u8> := values.as_bytes()
```

The declarations are `slice<u8>.view_le<T>() -> Option<slice<T>>` and
`slice<T>.as_bytes() -> slice<u8>`; calls have no written type argument.
`view_le` infers `T` from the complete expected result type, and `T` is exactly
`u16`, `u32`, `u64`, `i16`, `i32`, `i64`, `f32`, or `f64`. It returns `None`
unless the byte length is nonnegative and a whole multiple of `sizeof(T)` and
the pointer is aligned to `alignof(T)`. On a supported little-endian target it
otherwise preserves the pointer and divides the length by `sizeof(T)`; a future
big-endian target rejects the operation at compile time. `as_bytes` preserves
the pointer and scales the length by `sizeof(T)`.

Both operations are Pure descriptor views: they allocate nothing, copy no
payload, retain the receiver's exact storage generation and access authority,
and cannot outlive the source. A `mut` header does not make immutable backing
writable. Scalar `_le`/`_be` accessors remain the alignment-1 route for packed
wire data and are not defined in terms of the naturally aligned view. No
automatic-vectorization or final-machine-SIMD result is promised merely by
constructing the view. Plan 78 owns the exact validation and implementation
matrix.

### Literals and Escapes

A string literal is double-quoted and **single-line** — a raw newline inside a literal is a
compile error (multi-line text is composed with `\n` or a `builder`). A `char` literal is
single-quoted and holds exactly **one Unicode scalar value** (`'A'`, `'あ'`; surrogates are not
scalar values and are rejected).

The escape set — the same in both forms, `\"` in strings, `\'` in chars:

```text
\n \t \r \0    newline / tab / carriage return / NUL
\\             backslash
\" or \'       the delimiter
\u{...}        1-6 hex digits, any Unicode scalar value
```

An unknown escape is a **compile error**, never passed through silently.

### No Implicit Concatenation Allocation

`str + str` is a **hard compile error** — `+` never concatenates strings. A concatenation is a heap
allocation, and an allocation must always be visible in source ("nothing hidden"); allowing `a + b`
to allocate silently would also be a second way to build a string when there is already one. So there
is exactly one way, and it is explicit:

```align
msg := a + b // compile error: `+` does not concatenate strings — use a builder
```

```align
b := builder()
b.write("hello ")
b.write(name)
msg := b.to_string()
```

`builder` is a nameable opaque Move type. A helper parameter such as
`borrow mut output: builder` may append through all existing `write*` methods;
the caller supplies a mutable binding and retains ownership after the call.
Shared `borrow` is read-only, including through scope tails and selected branches.
A borrowed builder cannot be moved, returned, captured, or consumed by
`to_string()`. Exclusive whole-owner replacement follows ordinary Drop-before-store
rules. By-value parameters and results transfer the owner. Append copies text bytes
and retains no input view; parameter passing itself allocates nothing. Builder
aggregate placement and function-value formation remain outside the admitted surface.

`b.len() -> i64` on a bound `builder` reports initialized UTF-8 bytes, including
embedded NUL, independently of reserved capacity. It takes no arguments and is
Pure, nonconsuming and allocation-free. Immutable locals and admitted shared,
exclusive or by-value helper parameters may observe it; bind temporary or
control-result receivers first. The Copy result retains no owner or view and
may outlive the builder. Later writes and consuming `to_string()` remain valid.
An unrepresentable initialized count raises the allocation-size hard error;
there is no wrapping or saturation.

`b.bytes() -> slice<u8>` on a bound `builder` borrows its exact initialized
UTF-8 prefix, including embedded NUL. It takes no arguments, evaluates its
receiver once, and is Pure, nonconsuming and allocation-free. Empty views are
valid; capacity is never exposed. Immutable locals and admitted shared,
exclusive or by-value parameters may read; bind temporary/control receivers
first. The view is always read-only, including through returned values,
subranges, typed reinterpretation and admitted view carriers/captures.

Every reached `write*`, including an empty write, invalidates previous views of
that builder. Finish, move, replacement and actual Drop also end them. A fresh
view after writing is valid; independent builders, copied scalars and explicitly
owned copies remain usable. The same rules apply through helpers and control
flow. A helper may return a view of a borrowed caller-owned builder, with its
inferred lifetime; it cannot return a view of its own local builder. Writes
reserve the selected receiver through eager argument evaluation. A diverging
argument performs no write, and a still-aliasing text argument is rejected
before code generation rather than implicitly copied. Builder aggregate/capture/
function-value admission and typed-builder element rules are unchanged.
[Plan210](docs/impl/210-text-builder-byte-views.md) owns the complete contract.

```align
fn append_name(borrow mut output: builder, name: str) {
    output.write("hello ")
    output.write(name)
}
fn greeting(name: str) -> string {
    mut output: builder := builder()
    append_name(output, name)
    return output.to_string()
}
```

### Static String Meta

String literals carry meta at compile time.

```text
len
hash
ascii
utf8_valid
json_escape_needed
html_escape_needed
```

On the surface they are treated as `str`.

### Const String Pool

The following can be placed in a const string pool.

```text
literal strings
JSON field names
template static parts
HTTP header names
```

### Scan Once

Do not scan the same byte sequence repeatedly.

The standard parser reuses scan results.

---

## 13. Template

Templates are analyzed at compile time, not parsed at runtime format time.

```align
msg := template "Hello {name}, score={score}"
```

Internally it expands to:

```text
write_static("Hello ")
write_value(name)
write_static(", score=")
write_value(score)
```

Only the plain `template "…"` language form is shipped. The former `html "…"`, JSON-template,
and expression-level `raw(...)` sketches are not accepted syntax. The implemented `pkg.template`
capability leaves this formatter unchanged and instead supplies an opaque HTML builder: ordinary
`write` escapes text with the shared five-entity table, while the package's `raw` function is the
one explicit unescaped append. Contextual language-template parsing remains deferred.

---

## 14. JSON

**Mixed borrowed and owned graphs (AM-R02).** One selected recursive JSON graph
admits `str` beside `string`, including Option, dynamic-array and nested-record
positions, for record and AoS record-array roots. A transitive owned string still
selects this route; other roots, constructors, layout/depth restrictions, SoA and
scanner admission stay unchanged. Both encoders shared-borrow the complete input,
including transitive text through cap evaluation, and return an independent owned
`Result<string, Error>` with identical bytes on bounded success.

Decode individually owns every string and array spine, including inside arenas.
Clean `str` borrows input; selected escaped `str` uses the explicit enclosing arena
or returns `Error.Code(1)` when none exists. A mixed result conservatively retains
both input and arena lifetimes; fully owned graphs retain neither. Drop releases
owners only, including on partial failure; `array<str>` owns its spine, not its text.
No implicit clone, hidden arena or second ownership model is introduced. Plan193
owns the exact V4 descriptor/envelope and interface19 transition, including distinct
Str/String identity despite equal machine headers; the native ABI is unchanged.
This replaces earlier mixed-view exclusions and JSON transport versions below.

**Owned record-array decoding (R133).** `json.decode(input)` also infers
`Result<array<R>, Error>` for the same closed V4 graph used by record decoding and
embedded arrays. Every reachable owner is individually allocated, including inside
arenas; fully owned results allow input to expire after the call, while mixed
results retain the text lifetimes above. Empty arrays allocate nothing. Rows are
allocated as they are read; malformed text and schema failure alike free completed
rows and the partial row before `Error.Code(1)`. Element views remain bounded by the
array owner and any borrowed text. Plan188 owns root admission and cleanup; Plan193
supersedes its mixed-view exclusion and graph version. SoA/scanner stay unchanged.

**Owned string-array decoding (V005).** The inferred target of `json.decode(input)`
may be `array<string>`. A complete UTF-8 JSON array of strings produces an
independent owned array, including inside an arena. Clean and escaped elements
own their decoded bytes; escaped U+0000 is valid. Malformed elements, separators,
UTF-8, escapes or trailing input return `Error.Code(1)` and free every completed
payload before exposing a result. Empty arrays allocate nothing; other arrays
own one header spine and each nonempty string payload. Index views retain the
array owner's lifetime. Plan183 owns the array ABI and cleanup matrix.

**Borrowed string-array decoding.** With `array<str>` as the expected target,
`json.decode(input)` accepts one complete UTF-8 JSON array of strings. A
nonempty result owns one array of headers. Unescaped elements borrow the input.
Escaped elements, including escaped U+0000, use the innermost active arena.
An escaped element without an arena, malformed input, trailing data or an
unrepresentable header extent yields `Error.Code(1)` without publishing a
partial array. Empty arrays allocate nothing. A selected view may survive
replacement of the array while its input and any decode arena remain live.
Plan262 specifies the shared parser, native output and lifetime checks.

**Owned string-root decoding.** The inferred target of `json.decode(input)` may
be `string`. It accepts one complete UTF-8 JSON string, including existing
escapes and escaped U+0000, with JSON whitespace before/after. Clean and escaped
text both return independent owned bytes, even inside an arena. Empty output is
null/0 with no allocation; nonempty output owns one exact decoded-byte allocation.
Malformed UTF-8/strings, other JSON shapes and trailing input return
`Error.Code(1)` without a partial result or retained allocation. The output may
outlive input/arena; views of it retain its owner's lifetime. Bare `str` and
`char` remain separate. Plan203 owns exact validation, publication and cleanup.

**Document subtree encoding (R158).** Both encoders additionally accept a named
`json.doc` local or parameter, including a named `get`/`at` result. Every real
JSON kind is encodable; Missing returns `Error.Invalid`. By default, output is compact JSON
preserving member/element order, duplicate members, exact number tokens and
original string/key escape spellings. Huge numbers never pass through i64/f64;
escaped Unicode and NUL keep their decoded meaning. This is not canonicalization.
The call borrows source bytes and parse arena through eager limit evaluation and
encoding; success returns one independent owned string valid after both expire.
Negative/exceeded inclusive bounds return `Error.Invalid` with no partial owner;
exact fit succeeds and negative bounds skip traversal. Capacity growth stays
within the bound, with no decoded-string or traversal heap scratch. Earlier parse
storage, allocator rounding and realloc overlap are outside that output bound.
Typed encoder bytes, ordinary `json.doc` field exclusions and terminal allocation
policy remain unchanged. Plan237 owns the complete contract and acceptance.

**Explicit document policy (R159).** An additional final argument to either
encoder may be the ordinary Copy record `json.encode_options`, with three
required Boolean fields in order: `space_after_comma`, `space_after_colon`,
`reescape_strings`. Omission is equivalent to all false. The first two fields
insert exactly one ASCII space after each separating comma or object colon;
empty containers gain no space. Re-escaping incrementally decodes keys/strings:
quote/backslash and backspace/formfeed/newline/return/tab use short JSON escapes,
other C0 controls use lowercase `\u00xx`, slash is literal, and other Unicode
scalars (including paired surrogates and U+2028/U+2029) use raw UTF-8. No Unicode
normalization or HTML escaping occurs. Order, duplicates and number tokens remain
exact under all eight combinations. Options apply only to `json.doc` sources;
typed encoders retain their existing signatures and byte policy. Limit then
options evaluate once while the source remains reserved; all separator/escape
bytes count toward the inclusive cap. Rendering stops at failure without a
full-string normalization buffer or pre-counting pass. Plan238 owns the exact
policy, native ABI and acceptance; all other R158 ownership/error limits remain.

**Stable field sources (AM-R11).** Both encoders accept a named local or a nested
record-field path rooted in one, including already-admitted shared parameters
and match bindings. Only the selected type must satisfy the existing complete
JSON schema; nonselected fields do not participate. The call borrows that place
without moving or cloning it and returns an independent owned string. The eager
byte limit conservatively reserves the enclosing root and transitive backing
through completion. Plan227 owns exact source identity and validation.

**Indexed records (V010).** `json.encode(rows[i])` and
`json.encode_bounded(rows[i], max_bytes)` accept a whole record from a stable
named fixed array, dynamic AoS array or slice, including ordinary field paths
and admitted borrowed bindings. Check indexed access, the complete record
schema, then the exact `i64` limit if present. Evaluate the index once with
ordinary hard bounds checks before evaluating the limit once. A terminating
operand skips all later work. Move records follow the indexed shared-call rule
and reserve the source from index evaluation through the call. Copy records
pass the indexed value with its existing view lifetimes. Neither path takes
ownership or allocates input storage. Temporary bases, SoA, primitive elements,
`rows[i].field` and render options remain excluded. [Plan272](docs/impl/272-indexed-json-records.md)
preserves the same bytes, independent output and errors as a named record.

**Dynamic array roots (R87).** Both encoders borrow a dynamic array using the same
existing element grammar as its JSON record field: supported integers, floats,
bool, str, string, and accepted AoS record schemas. Root bytes equal the embedded
array value bytes; empty arrays encode as `[]`. Input remains reusable and the
owned output may outlive it. Exact-fit bounds succeed; negative/exceeded bounds
and selected nonfinite floats return `Error.Invalid` without partial output.
There is no implicit copy, wrapper, new element constructor or decode expansion.
The owner reopened this restriction explicitly; plan 59 supersedes earlier bare
dynamic-array encoding exclusions. Its V4 graph still describes the element
record, while the typed source authenticates the array container.

**R63 contract (2026-09-10).**
[R63 exact contract](docs/impl/47-json-numeric-contract.md) is authoritative for JSON numeric conversion and encoder results.
Both `json.encode(value)` and `json.encode_bounded(value, max_bytes: i64)` return
`Result<string, Error>`. They read the source without consuming it and transfer
one free-standing output buffer on success, including inside an arena, without
a final copy. Nonfinite selected floats, negative caps and exceeded caps return
`Error.Invalid`; no partial output is published. Allocation failure retains the
terminal policy. Decode rounds directly to f32/f64, nearest/ties-even, preserving
signed zero and subnormals; a nonfinite rounded result returns `Error.Code(1)`.
`json.doc.as_f64` returns None for that range failure while grammar-valid huge
numbers remain navigable/skippable. JSON number grammar rejects leading zeros.
Finite encode retains source-width shortest-significand fixed-point spelling,
including `.0` and `-0.0`; ordinary templates/print are unchanged. Owned graphs
admit f32/f64 at every existing scalar/Option/array leaf. Other root/container exclusions remain. Descriptor/envelope V3 and interface 11 -> 12 replace V2 without
compatibility paths. This amendment supersedes earlier float exclusions,
infallible `encode -> str`, V1/V2 transport and rollout descriptions below;
older golden vectors remain historical. The owner explicitly reopened R63, so
this request has no further friction-count prerequisite. Performance requires
local before/after evidence under the plan, not an unmeasured speed claim.

JSON is treated as a near-core feature of Align.

The reason is that all of Align's strengths come into play.

```text
SIMD scan
scan once
zero-copy
arena
typed decode
builder encode
```

### Typed Decode

```align
user: User := json.decode(data)?
```

### Zero Copy

Decoded clean `str` leaves remain views into the input buffer without text allocation,
including leaves inside arrays or nested fields. Array spines have their own allocation;
numeric scalar arrays copy their elements into the owned buffer. JSON string tokens accept the RFC 8259 escapes `\"`, `\\`, `\/`, `\b`,
`\f`, `\n`, `\r`, `\t`, and `\uXXXX`; raw C0 bytes, malformed escapes, and invalid
surrogate sequences are errors.
A selected escaped `str` is materialized exactly once in the caller's enclosing arena and the
decoded value is region-bounded by both input and arena. Outside an arena, a selected escaped string
is a decode error; clean strings retain the input-view path. Ignored escaped keys and values are
validated without proportional scratch allocation.

To make a decoded value outlive its input, the user clones it explicitly:

```align
first_name := arena {
  data := fs.read_file(path)?
  users: array<User> := json.decode(data)?   // views into `data`
  process(users)?                             // zero copy, cache-local
  users[0].name.clone()                       // explicit copy to escape the arena
}
// `first_name` outlives the arena; the views in `users` do not.
```

The compiler never silently inserts a copy on escape — allocation stays visible in source
("Nothing hidden") and the cost class stays predictable. Text `.clone()` allocates an
independent owned string even inside an arena; `.clone_in(region)` explicitly selects
region-owned text instead.

### Recursive borrowed and owned records

A natural-layout record or AoS record-array root selects the materializing route
when its complete reachable graph contains an owned `string`. The shared graph
admits fixed-width integers, f32/f64, bool, str/string, nonempty natural-layout
records, non-nested Options and dynamic arrays of supported scalars or records.
Arrays of options/arrays, char, sums, fixed arrays and explicit layout/alignment
remain excluded. The graph is acyclic with at most 128 record/option/array levels.
A graph with no owned text retains the existing route.

Declared `string` fields expose materialization before execution; declared `str`
fields preserve input/arena borrowing. Missing and null become None, encoding omits
None, and Some("") remains distinct. Range checks, declaration-order bytes and
partial owner cleanup are shared by decode and both encoders. Plans25/47 fix the
unchanged recursive/numeric contract; Plan193 fixes mixed lifetimes and V4 identity.

### Struct as Schema

```align
User {
  id: i64,
  name: str,
  active: bool,
}
```

From a struct definition, the following can be generated.

```text
decode
encode
encode_bounded
```

That is the whole generated typed-schema surface: there is no `validate<T>` (decoding and
discarding *is* validation — one way) and no public `field_table<T>`. The implemented
`encode_bounded` applies a caller-supplied byte limit to the same generated encode plan and
returns one independent owned string on success. The compiler holds per-field information (name, length, hash, first byte, offset, escape info) at compile
time to drive the scanner, but it is an internal artifact with no source-level name. See §18.1
`core.json`.

### SIMD Scan

The JSON scanner finds the end of a string and its escapes with SIMD.

```text
" \ control characters
```

### Dynamic (schema unknown): `json.doc`

When the shape is not known at compile time, `json.doc` is the lazy document view — parsed **once**
into an arena-backed tape (no serde-style per-node heap tree, no `map` type). It is a **Copy** view
handle region-tied to `min(input, arena)`, so it — and any `str` / sub-doc read of it — cannot escape
the arena that owns the tape.

```align
arena {
  d := json.doc(body)?                       // Result<json.doc, Error> — malformed input is Err
  match d.kind() { Object => …, Array => …, _ => … }   // json.kind: Object/Array/Str/Number/Bool/Null/Missing
  id := d.get("id").as_i64() else 0          // navigate then read a leaf
  first := d.get("tags").at(0).as_str() else "?"
}
```

Navigation is **total and Missing-propagating**: `d.get(key)` (object member) and `d.at(index)`
(array element) always return a `json.doc`; a missing member / out-of-range index / navigation on a
non-container yields a `Missing` doc, which propagates through further navigation so absence surfaces
**once** — as `None` from a leaf accessor. The leaf accessors `as_str` / `as_i64` / `as_f64` /
`as_bool` return `Option` (`None` when the value is not that kind); `d.kind()` returns the builtin
`json.kind` sum type and distinguishes JSON `null` from absence (`Missing`). `as_str` is a zero-copy
view into the input, except an escaped string, which is unescaped into the parse arena. `d.len()` is the member / element count (0 on a non-container); `d.key(i) -> Option<str>` is
the i-th object key in document order — so an object is read as ordered data (keys + `elems()[i]` values)
without a `map` type. `d.elems()` materializes one level (each array element, or each object member
value) as a `slice<json.doc>` — arena-backed, built once (so iterating with `elems()`+`[i]` is O(n),
vs `at(i)`'s O(i) per call), indexable and `len`-able like any slice, and nameable as a
`fn f(xs: slice<json.doc>)` parameter (a level walked by recursion). The types `json.doc` and
`json.kind` are nameable, so a `fn f(d: json.doc)` helper factors doc code out. `json.doc` (and
`elems()`) need an enclosing `arena {}`, like the direct-to-`soa` decode.

`d.keys() -> slice<str>` materializes an object's decoded keys in document order,
including every duplicate; `keys()[i]` pairs with `elems()[i]`. Non-objects,
Missing and empty objects return an empty slice. The zero-argument call requires
an explicit enclosing arena: one contiguous key-header array and each escaped
key's exact decoded bytes are allocated there; clean keys borrow the input.
The slice and its elements depend on both the doc's input/parse arena and this
materialization arena. Work is O(member count + key bytes), with O(1) indexing;
repeated calls materialize again. Escapes include Unicode surrogate pairs and
embedded U+0000. No new error model is introduced: parsing remains fallible,
while arena allocation exhaustion remains terminal. `key(i)` retains its O(i)
prefix walk and parse-arena decoding. See [Plan186](docs/impl/186-json-doc-keys.md).


---

## 15. Safety

In ordinary code the following are forbidden or restricted.

```text
use-after-free
uninitialized read
data race
manual free
raw pointer
unchecked cast
```

Dangerous operations are only in an `unsafe` block. The `raw.*` surface manages flat memory with a
`raw` byte pointer:

```align
unsafe {
  none := raw.null()        // explicit null pointer for a native ABI argument or sentinel
  empty := none.is_null()   // the only null test — `bool`, valid on any `raw`
  p := raw.alloc(16)        // 16 bytes → a `raw` pointer
  raw.store(p, 0, 42)       // write a flat value at a byte offset (type from the value)
  x: i64 := raw.load(p, 0)  // read it back (type from the annotation — no turbofish, like decode)
  q := raw.offset(p, 8)     // advance by 8 bytes → a new `raw` pointer
  raw.free(p)               // manual free; a `raw` is Copy and never auto-dropped
}
```

`raw.offset(p, n)` is byte-granular pointer arithmetic: it returns `p` advanced by `n` bytes as a
new `raw`, for stepping through a buffer or handing an interior pointer to C. It is distinct from
the inline byte offset of `load`/`store` — that one addresses a value, this one produces the pointer
itself. The result's validity is the enclosing `unsafe` block's obligation, exactly like the
pointer it derives from. So is what it writes: memory which a shared `borrow` holds at that time
does not change until the borrow ends, and the compiler relies on it.

`raw.null()` is the only null-pointer constructor and is explicit at the unsafe boundary; a raw
pointer is tested with `p.is_null()`. The sole compile-time exception is the exact initializer of an
immutable module constant (`NULL: raw := raw.null()`), which merely names that target null pointer
and emits no operation. There is no general null value in ordinary Align types.
The stored/loaded type is inferred (from the value
for `store`, from the expected type for `load`) —
Align has **no turbofish**, so an explicit `raw.op<T>(...)` is not the surface. (An unchecked pointer
cast / reinterpret is a later `raw.*` op.) The admitted flat values are primitive scalars, `raw`
pointers, and eligible non-empty `layout(C)` structs. Storing a `raw` pointer makes package-owned
native handle tables explicit without converting an address to an integer; loading it requires an
expected `raw` type just as a scalar load requires its scalar type. A function
containing `unsafe` is inferred impure, so it can never be a `par_map` callee — the danger stays
visible and traceable.

### Foreign functions (FFI)

A C function is declared `extern "C"` and called like any other function — but only inside `unsafe`,
because foreign code is outside the safe core and can violate every invariant (ownership, no-alias,
non-null). A direct call or a non-escaping pipeline/reducer/sort callback is valid only when that
invocation expression is lexically inside `unsafe`. An extern declaration cannot be formed into a
first-class function value: the current function-value type has no unsafe-call permission that
could remain visible after escape.

```align
extern "C" fn abs(x: i32) -> i32       // one declaration
extern "C" {                           // or a braced group
  fn sqrt(x: f64) -> f64
  fn memset(p: raw, c: i32, n: i64) -> raw
}

fn main() -> i32 {
  unsafe {
    p := raw.alloc(4)
    memset(p, 0, 4)        // hand the `raw` pointer straight to C
    raw.free(p)
    return abs(-7)         // 7 — a direct native call into libc
  }
}
```

The declaration is **bodyless** and bound to the C symbol `name` (never mangled). Because Align is
AOT-compiled via LLVM with no GC, a foreign call is a direct native `call` — no marshaling, pinning,
or stack-switch — and a `slice`/`str`/`raw` hands its pointer straight to C. Only `extern "C"` is
supported. Parameters admit integer and float scalars, `raw`, `str`, numeric `slice<T>` (including
`bytes`), and an eligible non-empty `layout(C)` struct. Returns admit `()`, integer and float
scalars, `raw`, and an eligible non-empty `layout(C)` struct; a view never returns. The later
by-value-struct section gives the target-specific eligibility gate. A function that calls an extern is inferred impure
(it contains `unsafe`), so it can never be a `par_map` callee. This is the keystone of the library
strategy: `std`/`pkg` **own the memory wrappers and borrow the mathematical engines** (wrapping
`libzstd`, `sqlite`, … via FFI) rather than reimplementing assembly-tuned algorithms in Align.

### Passing a view (`str` / `slice` / `bytes`)

An Align view is a `{ptr, len}` pair; as an extern **parameter** it lowers to just its **data
pointer** (a C `char*` / `void*`). The length is passed separately by the caller when the C function
needs it — matching the C `(ptr, len)` idiom, one Align argument becoming one C pointer argument:

```align
extern "C" fn write(fd: i32, buf: str, count: i64) -> i64

unsafe {
  msg := "hello\n"
  write(1, msg, msg.len())   // buf → char*, length passed explicitly
}
```

A view is **not** a valid return type (a bare C pointer carries no length — a C function returning a
pointer maps to `raw`). And an Align `str`/`slice` is **not NUL-terminated** (it is a length-bounded
view), so only hand it to length-based C functions (`memcmp`/`memcpy`/`write`/…); a NUL-terminated
API (`strlen`, `printf "%s"`) would read past the end — the programmer's `unsafe` responsibility.

### Linking an external library (`link("name")`)

libc and libm symbols resolve with no extra flag (they are always linked). Any *other* C library is
named by a `link("name")` clause on the extern block — the driver links `-lname`, and the dependency
is visible right at the declaration ("nothing hidden"):

```align
extern "C" link("z") {                 // links libz
  fn compress(dst: raw, dstlen: raw, src: str, srclen: i64) -> i32
}
```

A block names one library; several blocks may share or differ, and a repeated name links once. This
is the mechanism the library-wrapper strategy rides on — `std`/`pkg` own thin Align wrappers and
`link(...)` the mature C engines rather than reimplementing them.

### Opaque native resources

A package may turn a persistent non-null native pointer into an opaque Move resource with a
type-owned Drop hook:

```align
import pkg.db.internal.resource

pub resource conn = pkg.db.internal.resource.drop_conn
pub resource stmt<P, R> = pkg.db.internal.resource.drop_stmt
```

The hook is a `pub` function in the package's allowed `internal` subtree, accepts only `raw`, returns
unit, and performs native destruction inside an `unsafe {}` body; Align does not add `unsafe fn`
syntax. Resolving the resource declaration synthesizes a non-user-callable hidden support thunk in
the declaring producer. Resource type metadata carries that thunk's symbol and ABI fingerprint, so
an importing unit can emit Drop and link the producer without importing the internal source module.
A resource is one opaque pointer, always Move, and calls the thunk exactly once on ordinary
cleanup. Only the declaring module and its descendant module subtree may use
`resource.from_raw`, `resource.from_raw_borrowed`, `resource.view_from_raw`,
`resource.view_mut_from_raw`, `resource.raw`, and
`resource.into_raw`; `unsafe` does not bypass this representation privilege. The Drop-hook module
need not import the declaring module, so a root resource may name an internal raw Drop hook while
driver descendants construct the root type without a module cycle. The `internal` import rule keeps
the `pub` source hook outside consumer APIs.
`resource.borrow(r)` returns a Copy `resource_ref<R>` tied to the owner's inferred generation.
Owner move/Drop or a `borrow mut` call invalidates it. Resources and references are non-Send by
default. This is the one mechanism used by native `std` handles and FFI-backed `pkg` libraries; safe
APIs never expose `raw` or manual destroy.

In v1, `resource.into_raw` consumes only a standalone initialized resource local or by-value
resource parameter owned by the current function. A field, element, projection, borrowed/out
parameter, or temporary is rejected. This keeps one aggregate cleanup bit exact rather than adding
hidden per-field ownership state.

`resource.from_raw_borrowed(ptr, parent_ref)` creates an owned child resource tied to one parent
resource generation; the compiler keeps the parent alive until the child drops.
`resource.view_from_raw(owner_ref, ptr, len)` is the native zero-copy view constructor: inside
`unsafe`, and only in the resource's declaring/internal code, it returns an expected `Option<str>`
or `Option<slice<FFIScalar>>` tied to that owner generation. `None` reports a negative
length, a length of `2^62` bytes or more, a non-empty null pointer, misalignment, pointer-end
overflow, or invalid UTF-8 for `str`; an empty null pointer is a valid empty view. Foreign range validity remains the unsafe wrapper's proof
obligation. There is no owner-free safe conversion from `raw` to a view.


`resource.view_mut_from_raw(owner, ptr, len)` is the unsafe privileged writable
counterpart. Its owner must be a bound mutable owning resource local, including
`borrow mut R`, never a shared reference, temporary or partial Move field. The
expected result is `Option<slice<FFIScalar>>`; `str` is excluded. Length is i64
in elements. Both constructors reject pointer-end overflow before pointed access.
The wrapper proves the entire range initialized, live, writable, uniquely owned
and free of foreign concurrent access, including external transfer completion.
Formation allocates/copies nothing and retains the existing resource/parent
generation, including empty views. Later operands cannot retire the selected
owner. Actual byte writes retain the descriptor and owner generation but expire
all overlapping UTF-8 observations, including native `str` construction. Owner
move, replacement, Drop, into_raw and exclusive whole-owner calls end the view.
Aliases from one resource cannot prove disjointness. Ordinary helper returns
remain read-only under Plan240; a producer helper performs writes while explicitly
borrowing the owner mutably. Plan244 owns the exact admission and temporal matrix.

### `layout(C)` — a C-compatible struct layout

A struct's memory layout is normally the compiler's own business — a non-`layout(C)` struct has an
**unspecified field order**, and the compiler reorders fields by descending alignment to eliminate
padding (§9). A `layout(C)` attribute pins it to a **stable, C-compatible flat layout** —
declaration order, natural alignment, no reordering — so the struct can cross the FFI boundary:

```align
layout(C) Point { x: i32, y: i32 }   // composes with align(N), in any order

unsafe {
  p := raw.alloc(8)
  raw.store(p, 0, Point { x: 30, y: 12 })   // write a struct into raw memory
  a: Point := raw.load(p, 0)                // …and read it back (or read one C wrote)
  raw.free(p)
}
```

Among structs, only a `layout(C)` struct may be moved through a `raw` pointer (`raw.store`/`raw.load`
of a whole struct), because only it promises a fixed representation — this is the pointer-based FFI
pattern (hand C a buffer, read/write structs in it). Primitive scalars and `raw` pointers are the
other admitted flat values. Its scalar fields must be FFI-mappable (integers, floats, or `raw`
pointers). A pointer field has native pointer size/alignment and remains non-owning: the record
is Copy, adds no Drop, and never extends a pointee lifetime or grants dereference authority.
Ordinary raw fields use the same non-owning pointer contract (Plan236); generic
`layout(C)` declarations remain rejected.
[Plan137](docs/impl/137-c-layout-raw-fields.md) records the exact field and validation contract.

Fixed numeric fields `[P; N]` are also C-compatible when P is an integer or
floating-point C scalar and N is positive. Elements are contiguous inline values
with P's native size/alignment; ordinary C field and tail padding still apply.
They retain Copy semantics through raw storage and supported by-value foreign
calls. Zero-length C fields, bool/char/raw-pointer arrays, nested arrays/records,
views and owning elements remain excluded; ordinary Align zero-length arrays
are unchanged. Naked fixed arrays do not become extern parameters or results.
[Plan233](docs/impl/233-c-record-fixed-arrays.md) owns the fixed-field contract.

### By-value structs

Concrete nonempty `layout(C)` records cross `extern "C"` by value on x86-64
Linux and little-endian LP64 ARM64 Linux/macOS. Their fields use the C scalar and fixed numeric domain above. Calls retain the existing unsafe permission,
Copy semantics and pointee obligations.

On **little-endian LP64 x86-64 Linux (SysV AMD64, GNU/musl)**, records up to
16 bytes pass/return in INTEGER or SSE register classes. Padding-only trailing
eightbytes consume no register. An argument uses registers only when every
occupied eightbyte fits the remaining class registers; otherwise the complete
argument uses an aligned by-value stack copy. Larger arguments use the same
MEMORY path. A failed aggregate assignment consumes neither register class, so
later arguments can still use the remaining registers. Large results use a
separate aligned caller-owned result slot whose hidden pointer consumes the
first GP argument register. Declaration and call share typed byval/sret
attributes; argument alignment is max(record alignment, 8), result alignment is
the record alignment. Explicit record alignment and full padded size are retained.

On **ARM64 Linux (AAPCS64) and macOS (DarwinPCS)**, the complete admitted flat
record domain supports arguments and results, including explicit `align(N)` and
register exhaustion. One to four equal floating-point fields without additional
object padding use the homogeneous floating-point rule. Other records up to
16 bytes use the platform's integer/aggregate form; larger records use a distinct
aligned caller-owned stack copy for each argument and caller-owned result storage.
C changes to a by-value parameter cannot modify the source record. ABI scratch
covers full padded storage, is reused across loop iterations, and adds no heap
allocation or pointee ownership. Native code may not retain that temporary copy
or result pointer beyond the call. Narrow integer extension follows the target
ABI on both declarations and calls. Fixed compiler/runtime symbols keep their
registered ABI; source record-value declarations cannot redeclare those symbols.

Both ABI families preserve the same Copy and temporary-storage rules above.
[Plan138](docs/impl/138-aarch64-c-record-values.md) and
[plan139](docs/impl/139-sysv-memory-c-record-values.md) fix their physical types,
attributes and native acceptance matrices. Unsupported targets, including Windows,
x86-64 Darwin, x32/ILP32, big-endian and unknown OS environments, remain rejected
before LLVM declarations. Variadics, callbacks and other target ABIs remain deferred.

### Not in FFI v1 (deliberate boundaries)

- **`bool` / `char` as FFI types.** Use the integer types, which map to C unambiguously: a C `_Bool`
  is a `u8` (0/1), a C `char` is an `i8`/`u8`, a `char32_t` is a `u32` (a `wchar_t` is platform-sized
  — pick the matching integer width). Align's
  `char` is a 32-bit Unicode scalar (**not** a C `char`), so admitting it as an FFI type would invite
  the wrong mapping; `bool` is kept out for the same "one unambiguous way" reason (and to avoid the
  `i1`-`zeroext` ABI subtlety).
- **A typed pointer cast (`raw.ptr_cast<T>`).** With one opaque pointer type (`raw`) a *typed*
  reinterpret has nothing to reinterpret to; it earns meaning only once FFI grows typed/external
  pointers, so it is deferred until then.

Rust-style lifetimes are not exposed on the surface.
However, an obvious lifetime violation, such as a view escaping an arena, is a compile error.

---

## 16. AI Friendly Rules

### Formatter

The official formatter is mandatory. It normalizes **only meaningless variation** such as spacing / placement of `;` / trailing comma / alignment, and does not enforce the one-line ↔ multi-line choice (§4 Style and Convergence).

### Lint

Implemented checks include:

```text
huge struct copy
unnecessary heap       (immediate reads and nonescaping read-only boxes)
intermediate array before sum
unhandled Result      (a compile error when discarded as a statement)
unused import
lossy conversion      (narrowing / float->int / wide-int->float / char narrowing `as`)
wasteful default type (large literal array left to the i64/f64 default)
```

Allocation-in-loop, unnecessary-clone, branch-in-hot-loop, string re-scan, general implicit-copy
and index-walk-in-loop warnings remain deferred candidates. They are not emitted by the current compiler.

An integer cast warning is suppressed when finalized expression-local known
bits prove that every possible source value fits the destination interval.
Masks, bitwise operations and constant shifts may supply these facts. Unknown
facts retain the warning; this rule never changes cast execution.

An immediate numeric `.to_array().sum()` with no intervening pipeline stages
warns at the materializing source expression. The message suggests considering
the fused sum when only the sum is needed. Named or indirect array sources and
other terminals stay silent. Identical warning text/span pairs are emitted once
per diagnostics owner. This is structural advice, independent of profiling;
it changes no execution or allocation strategy and offers no automatic rewrite.
The exact admission, provenance and repetition contract is
[plan98](docs/impl/98-immediate-materialization-lint.md).


### Convergence Over Expression

The syntax limits equivalent forms so handwritten and generated code use the same conventions.

---

## 17. Modules

```align
module main

import core.json
import std.fs
```

Exports are explicit.

```align
pub fn main(args: array<str>) -> Result<(), Error> {
  return Ok(())
}
```

### Imports are a visible capability surface

A prefix-accessed library namespace must be `import`ed before use, so a file's header lists every capability it reaches ("nothing hidden"):

```align
import core.json
import std.fs

User { id: i64, name: str }

fn main() -> Result<(), Error> {
  data := fs.read_file("u.json")?     // needs `import std.fs`
  arena {
    users: array<User> := json.decode(data)? // needs `import core.json`
    print(users.len())
  }
  return Ok(())
}
```

Using `json.*` / `fs.*` / `io.*` / `log.*` without the matching `import` is a compile error; an `import` naming a module that does not exist is a compile error. The **language-syntactic** core — `Option` / `Result` / `?` / `else`, `arena`, the array pipeline (`map` / `where` / `reduce` / `sum` / …), the numeric methods (`x.abs()`, `a.min(b)`), `template "…"` — is always in scope and needs no import (requiring one would be requiring an import for syntax).

`core` is language-intrinsic and `std` is the OS boundary; both are compiler builtins today. FFI is
shipped, but moving std into Align still waits on the settled multiversioning, arena-allocation,
native-SoA-access, and library-distribution prerequisites; that future implementation change must
preserve these public module contracts.

### User modules (multi-file)

A program spans multiple files. A non-entry file declares its module name and exports functions and types with `pub`:

```align
// geom.align
module geom

pub Point { x: i64, y: i64 }      // exported type
pub fn area(w: i64, h: i64) -> i64 = w * h
fn helper() -> i64 = 1            // private — not visible to importers
```

```align
// main.align
module main
import geom

fn main() -> i32 {
  p := geom.Point { x: 2, y: 3 }  // an exported type is named qualified
  return geom.area(p.x, p.y) as i32
}
```

`import geom` resolves by **filename convention** to `geom.align` in the entry file's directory (its `module` declaration must match the filename). A nested path follows the directory tree: `import util.math` → `util/math.align` declaring `module util.math`, called `util.math.fn(...)`. A cross-module reference is written qualified — `geom.area(...)` for a function, `geom.Point` for a type — and reaches only `pub` members; a bare name resolves within the calling module (so an imported type *must* be qualified). Each module has its own function and type namespace, so two modules may define a function or type with the same name. That includes compiler-provided bare type aliases in non-entry modules: a same-module declaration wins locally, the builtin remains available by its provider-qualified spelling such as `core.Error`, and importers use the ordinary module-qualified user type. Entry-module declarations that would collide with an unmangled builtin canonical name remain errors.

A `pub` item's signature may name only `pub` types: a `pub` function's parameter and return types, a `pub` struct's field types, and a `pub` sum type's payload types (a `pub` constant's type is a scalar, `str`, a `slice<T>` of one, or the built-in `raw` type for the null sentinel — so any named element type is transitively `pub` by construction) must all be `pub` — a private type cannot leak through a public interface. The rule holds transitively (a type nested under `Option`, `array`, a tuple, or a fn-type is checked too), so a module's public interface is fully self-contained: everything it exposes is itself exported and usable by an importer. A **generic** `pub` function's *body* is part of its interface too — its template is instantiated in importing modules, where the defining module's private items do not exist — so a generic `pub` function's body may reference only `pub` same-module items (its params, locals, and type parameters aside): a private same-module function, type, or constant in a generic `pub` body is rejected at the defining module.

The module import graph must be a DAG: a cycle of `import`s — direct (`a` imports `b`, `b` imports `a`), transitive, or a module importing itself — is a compile error. Mutual dependency means the two modules are one unit of meaning: merge them, or extract the shared part into a third module both import. The restriction keeps every module's interface computable bottom-up (each module is checked against the already-checked interfaces of its imports), which is what makes per-module compilation and caching possible.

An imported `pub` sum type's variant is constructed qualified, the same way its type is named:
`pal.Color.Green` (tag-only) and `pal.Color.Code(40)` (with a payload). Together with holding,
returning, and `match`ing it, an exported sum type is fully usable across modules.

### Packages (the pkg layer)

A **package** is a *distribution-layer* unit — the module subtree a tool (or a human) vendors under
`pkg/` — and the compiler never learns what one is: resolution, visibility, effects, escape, and
capabilities all carry over unchanged from the module system above. The package graph, like the
unit graph, is discovered from `import`s + the filesystem, so a build is hermetic on reachable source
inputs (no manifest, no search paths, no registry lookup at compile time). Besides `.align` units, a
compiler-known static constructor may register an exact file as a content-hashed source input; it
cannot scan, execute code, read environment state, or access the network. A package is its root
module file `pkg/<name>.align` plus, optionally, its submodule tree `pkg/<name>/…`; a package's own
sibling imports are written absolute (`import pkg.web.internal.util`), the same path a consumer
writes, so vendoring is literally copying the subtree into `pkg/` — there is no develop-layout vs
installed-layout split. One version of a package exists per tree by construction (a `pkg/<name>/` can
exist once), so there is no version solver; an incompatible major version is a new name (`pkg.web2`).

The first import segment is a **trust tier**: `core` (language) / `std` (OS boundary) / `pkg`
(third-party) / anything else (this project). `core`/`std` are compiler builtins (never files); `pkg`
is the third-party area. A file's import header thus shows not just *what* it reaches but *whose*
code it trusts. Two path rules govern package edges (both pure path checks, no new syntax, no
package-boundary metadata):

- **The `internal` path rule.** An import whose path contains a segment `internal` is legal only from
  within the subtree rooted at that `internal` segment's parent: `pkg.web.internal.router` is
  importable from `pkg.web` and `pkg.web.*` only. This is what lets a package keep implementation
  modules private — without it, every module would be permanent public API. (A project-root
  `internal` with no parent prefix is visible project-wide; the rule is uniform.)
- **Layering.** A module under `pkg/` may import only `core` / `std` / `pkg` modules — never the
  consuming project's own modules. A vendored package that reached back into the project would
  compile in exactly one tree and invert the dependency arrow. This keeps the library layering
  `core → std → pkg → project` a compiler-checked fact, not a convention.

Visibility stays one model — module-level `pub` plus the `internal` path rule; there is no
`pub(pkg)` / export-list / re-export machinery (hide a module by path, hide an item by omitting
`pub`). Import aliases are not offered (they would hide provenance at the call site), so a call stays
fully qualified — `pkg.web.get(...)` — and the trust tier is visible at every use. Manual vendoring
(copy the subtree) is a complete dependency mechanism; a fetch tool and a lockfile that records
source provenance are a tooling concern that ends before the compiler starts (deferred).

---

# 18. Library Layout

## 18.1 core

`core` is the foundation, close to the language philosophy itself.

> This section is the design-intent catalog. The **exact shipped surface** per core area —
> verified signatures, ownership/effect classification, error/abort policy, pitfalls, test
> anchors, and which of the names below are not implemented yet — is maintained at
> std-design depth in `docs/impl/core-design/`.

```text
core.option
core.result

core.array
core.slice
core.chunks

core.vec
core.mask
core.bitset

core.map
core.reduce
core.scan
core.partition
core.sort

core.str
core.string
core.bytes
core.buffer
core.builder
core.array_builder

core.arena

core.json
core.template
core.test
core.codec

core.hash
core.math
```

Every name above is an importable module except `core.array_builder`: `array_builder<T>()` is a
language-intrinsic global (like `builder()`), listed here as a core area rather than as an `import`
target.

### core.codec

`core.codec` is the one canonical columnar **data-batch** wire format. It is not RPC. The v1
envelope `ALNCOL01` carries a row count and at most 1024 ordered, uniquely named `i64`, `f64`, `bool`, or `str`
columns. Its child buffers use the corresponding non-null Arrow physical layouts: contiguous
little-endian 64-bit values, an LSB-first boolean bitmap, or signed i32 UTF-8 offsets plus bytes.
The Align envelope and metadata are their own fixed canonical format, not Arrow IPC or the Arrow C
Data Interface. Nullability, nested types, dictionaries, compression, and schema reflection are
outside v1.

```align
batch := codec.open(input)?
index := batch.find("name") else { return Err(Error.Invalid) }
names := batch.strs(index) else { return Err(Error.Invalid) }
first := names.at(0) else ""
```

`codec.open(input: slice<u8>) -> Result<codec.batch, Error>` validates the complete envelope exactly once,
allocation-free. A malformed or noncanonical input is `Error.Invalid`. The returned Copy batch,
its names and `codec.i64_column` / `codec.f64_column` / `codec.bool_column` /
`codec.str_column` projections are zero-copy
views region-bound to the input and its storage generation. Metadata and typed projection are
total: a negative/out-of-range ordinal, absent name, or kind mismatch returns `None`; every typed
column uses `len` and `at`, and `at` returns `None` out of range. Numeric and
string-offset reads are alignment-1 little-endian loads, so wire validity never depends on the
address of the enclosing `slice<u8>`.

Encoding is explicit owned construction. `codec.encoder(rows)` creates one Move accumulator;
`put_i64` / `put_f64` / `put_bool` / `put_str` borrow and copy one exact-length named column, and
`finish()` consumes the accumulator into an owned `buffer`. An invalid row count, empty/duplicate
name, 1025th column, length mismatch, or v1 representability limit is `Error.Invalid` before mutation, so a failed
put leaves the encoder usable. Allocation remains visible at the encoder/output owner; OOM retains
the language-wide hard-abort rule. The exact bytes, validation precedence, ownership, regions,
deferrals, and independent golden vectors are fixed in `docs/impl/core-design/codec.md`.

### core.array / core.slice

```text
array<T>
slice<T>
chunks
map
where
reduce
scan
partition
sort
group_by
zip
```

### core.vec / core.mask

```text
vecN<T>      // vec2/vec4/vec8/vec16 (the width is in the name)
maskN<T>     // a comparison mask over a vecN<T>
dot
sum_where
select
```

### core.bitset

`bitset.view(storage: slice<u8>, count: i64) -> bitset` borrows packed bytes in low-bit-first order. A negative count or insufficient storage aborts. Indexing reads a `bool`; indexed assignment changes a single bit in writable storage. `bits[lo..hi]` retains the borrow even for unaligned or empty windows. `len()` and `count()` return the logical length and population count. `any()` and `all()` return false and true on empty input. Unused tail bits are ignored. The Copy descriptor holds a byte pointer, a bit offset and an i64 logical length. [Library reference](docs/impl/core-design/bitset.md)

### core.string

```text
str
parse_i64
string
bytes
buffer
builder
find
rfind
find_any
split
trim
trim_start
trim_end
contains
starts_with
ends_with
eq_ignore_ascii_case
```

Has a SIMD fast path in the standard implementation.

### Scalar float inspection and initialized bytes

`f32.to_bits() -> u32` and `f64.to_bits() -> u64` preserve the input encoding,
including signed zero and NaN payloads. Both scalar float types provide
`is_finite() -> bool`, `is_nan() -> bool`, and `is_infinite() -> bool`.
Finite includes zeros and subnormals; both infinities are infinite; all quiet
and signaling NaNs are NaN. These are Pure Copy operations with no allocation
or arithmetic on the input. They do not prescribe the NaN payload produced by
an earlier arithmetic operation. Vector receivers are excluded.

`buffer.filled(length: i64, value: u8) -> buffer` constructs exactly `length`
initialized bytes. Zero length is valid and acquires no payload. A nonempty
construction acquires one payload and initializes it in O(length) work; the
Move handle may allocate separately. Capacity is at least length, with no
allocator-exact equality promise. Invalid/overflowing counts fail before
allocation; allocation failure aborts. This is Pure explicit allocation.
The existing `buffer(capacity)` retains its best-effort empty read-window
contract. There is no separate zeroed constructor.

Both constructors accept an optional `alignment: i64`, default 1:
`buffer(capacity, alignment)` and `buffer.filled(length, value, alignment)`.
Arguments are evaluated once in source order. Alignment must be a power of two
from 1 through 536870912. Any other value aborts before payload or handle
allocation, including when capacity/length is zero or invalid; alignment
admission precedes size admission. Existing best-effort reservation and terminal
filled/growth failure policies remain. The first payload address is a multiple
of the requested alignment, including the non-dereferenceable empty sentinel.
Growth preserves alignment, while possibly moving the address; bounded reads
preserve both. Move/return transfers the guarantee with the owner; replacement
adopts the replacement's guarantee. Drop uses the matching allocation layout.
Borrowing, initialized length, usable capacity and view invalidation are
unchanged. This does not align interior offsets, promise physical residency or
speed, or strengthen LLVM view-load assumptions. `align(N)` remains the
struct/fixed-array storage attribute; constructor arguments select buffer payload
storage directly. See [plan 131](docs/impl/131-aligned-buffer-payload.md).

`buffer.try_new(capacity: i64, alignment: i64 = 1, pages: buffer.page_policy = Default) -> Result<buffer, Error>`
and `buffer.try_filled(length: i64, value: u8, alignment: i64 = 1, pages: buffer.page_policy = Default) -> Result<buffer, Error>`
provide Pure, explicit fallible construction (plan 135). Size is required;
alignment and page policy are optional trailing arguments. Arguments evaluate once in source
order. Admission first checks power-of-two alignment 1..536870912, then page policy and a
nonnegative count representable by the target allocation layout, including
alignment rounding. Invalid admission returns `Error.Invalid` before allocation.
Allocator refusal for either payload or handle returns `Error.Code(ENOMEM)`
(12 on supported Linux/macOS); handle refusal releases any acquired payload.
Success owns an independent Move buffer: `try_new` has length zero and usable
capacity exactly capacity; `try_filled` has length/capacity exactly length and
all bytes initialized to value. Zero needs no payload but still needs a handle;
nonzero uses one payload and one handle acquisition. Filled initialization takes
O(length) work. Alignment, move, Drop and view rules are the existing buffer rules.
Existing constructors and later growth retain their failure policies. Success
does not promise physical residency, later growth, or recovery from OS process
termination/overcommit failure during initialization.

All four constructors also accept a final optional
`pages: buffer.page_policy = buffer.page_policy.Default` after alignment.
`buffer.page_policy` is an import-free Copy enum with `Default` and `PreferHuge`.
For example, `buffer.try_filled(size, 0, 64, buffer.page_policy.PreferHuge)`
preserves the requested alignment on every supported OS, including after growth.
Default retains the existing allocation path without extra page advice.
PreferHuge currently adds a best-effort Linux optimization for fresh payloads
of at least 2 MiB; macOS and unsupported hosts accept it and allocate normally.
Smaller/empty payloads receive no advice. Growth retains the preference.
Huge-page backing, residency, reduced RSS and faster execution are not promised;
performance can improve or regress. Advice refusal adds no error; normal
size/alignment/allocation errors remain. Native admission checks alignment, then
policy tag (0 Default, 1 PreferHuge), then size. Invalid tags abort ordinary
construction or return `Error.Invalid` from try constructors. Arguments evaluate
once in source order. Eligible payloads own private mappings; advice covers only
complete payload pages. Drop or failed handle acquisition unmaps the exact
original extent. Plan 161 owns the mapping lifecycle and platform qualification.

`b.capacity() -> i64` is a Pure, zero-argument, nonconsuming query of a
buffer's usable read-window capacity, independent of initialized `b.len()`.
The existing stable local/field and borrowed-payload receiver rules apply;
no allocation or retained view is added. Successful `buffer(n)` reservation
publishes `n`, while invalid/unreservable requests publish zero. Filled buffers
have capacity at least length. Puts, appends and successful `read_line` retain
old capacity or raise it to the new initialized/body length. Short reads, EOF
and failed line reads retain capacity; decoded/returned buffers publish their
initialized length as capacity. `read_line` may grow beyond the old window;
capacity limits bounded fills. Hidden allocator spare bytes do not enlarge
that window. The result promises neither physical-memory residency nor future
growth success; existing best-effort construction and terminal growth/OOM
policies remain (plan 87).

`b.append_filled(length: i64, value: u8) -> ()` is the append member of the same
bulk-write family: it extends the published window of a `mut buffer` by exactly
`length` bytes of `value`, in one growth rather than a growth sequence or a call
per byte. Zero length is a no-op; a negative or overflowing length fails before
any write, the same terminal policy as the constructor. `buffer(capacity)`
reserves without publishing, so this is how a window grows by repeated bytes.
There are no typed `append_filled_S_E` suffix forms: the `fill_S_E` family
overwrites an already-published window whose length the writer already knows,
while an append form would have to introduce its own element-count grammar, and
no recorded program needs it yet.

### core.array_builder

```text
array_builder()                // heap; expected binding supplies T
array_builder(capacity: i64)    // heap with initial capacity
array_builder(out: region)      // explicit region
array_builder(out: region, capacity: i64) // region with initial capacity
b.push(v)               // append one element (mut receiver)
b.append(xs: slice<T>)  // bulk-append Copy-scalar elements (mut receiver)
b.len() -> i64         // initialized element count; shared, nonconsuming
b[i] -> T              // independent Copy element only; shared, nonconsuming
b.build() -> array<T>   // freeze into an owned array<T> (consumes the builder)
```

The constructor's omitted capacity is zero. A specified nonnegative capacity
reserves space for at least that many pushes without growth; initialized length
remains zero. Negative counts, count × stride overflow and target allocation-size
overflow abort before allocation; OOM aborts. Arguments evaluate once in source
order. Heap freeze still transfers its payload without copying; region freeze
still materializes one contiguous array in the selected region. Capacity does
not change element admissibility, ownership, lifetime or effects.

`b.len() -> i64` reports the initialized element count without consuming the
builder, allocating, or compacting region chunks. It is Pure and takes no
arguments. The query covers every admitted scalar/record, vector, mask,
fixed-array and fixed-record-array builder form, with the existing allocation
mode restrictions. Reserved capacity and element stride do not affect the count,
including zero-width region elements. Immutable bound locals and admitted
borrowed or owned helper parameters may query it; bind temporary or control
results first. The Copy result has no retained lifetime dependency. A count
outside i64 raises the allocation-size hard error without wrapping or saturation.
Growth and consuming freeze retain their existing rules; no element or byte
view is exposed before freeze.

`b[i] -> T` reads one initialized element from a bound `array_builder<T>` local
or admitted named parameter, including an immutable or shared-borrowed receiver.
T must already be admitted by the builder and satisfy the complete independent
Copy graph: every field, zero-length element and inactive payload contains no
view, owner, raw pointer or callable. This does not widen builder formation.
The receiver and i64 index evaluate once in that order; the complete builder
owner stays reserved through index evaluation and the value copy. Moving,
finishing, replacing or exclusively accessing it during the index rejects.
A terminating index performs no read. Check representable total initialized
length before signed bounds (`0 <= i < len`); overflow raises allocation-size
failure and an invalid index raises the ordinary hard bounds error, even for
zero-width elements or an unused result. Capacity is never readable length.
The Pure operation allocates nothing and retains no storage, region or generation
dependency. The copied value survives later growth, freeze, replacement and Drop.
Bind temporary/control receivers first. View-bearing and Move elements remain
unreadable before freeze; text-builder byte views remain outside this surface.

`array_builder<T>` is the **typed** member of the grow-then-freeze family — `builder`
grows a `string`, `buffer` grows bytes, `array_builder<T>` grows an `array<T>`. It is
the answer to "accumulate an unknown number of elements, then hand back one owned
array": the `loop`-and-collect output that a fixed array literal and the
pipeline's `.to_array()` (which needs its length known up front) cannot express.

```align
mut b: array_builder<i64> := array_builder()
mut i := 0
loop {
  b.push(i * i)
  i = i + 1
  if i >= n { break }
}
squares := b.build()          // owned array<i64>, fed to the pipeline
total := squares.sum()
```

It is an owned **Move** handle bound to one `mut` local (like `buffer`/`builder`).
An ordinary helper may temporarily receive that same bound owner through a `borrow mut`
parameter, mutate it, and return without consuming it; the builder still never becomes an
aggregate field:
it never rides an `Option`/`Result`/array/tuple, is not `print`/`==`-able, and
cannot be captured into a `par_map`/`spawn` closure. `push`/`append` grow it in
place (amortized doubling) and are **Pure** (in-memory growth, no I/O); `build`
**consumes** it (using it afterward is a moved-value error). Freeze is **zero-copy**:
the builder's storage is heap memory grown in place, and `build` is a pointer+length
retype into the `array<T>` — no element copy, and the array's own `Drop` frees the
whole buffer (a deep free for `array<string>`).

The individually owned heap `array_builder` holds **no views** that growth could invalidate.
This is why a directly growable `array<T>` was rejected:
a live element/slice borrow would dangle across a `push`. The builder confines
growth to a phase with no outstanding borrows, then freezes to the immutable,
borrowable `array<T>`.

The individually owned heap form accepts **Copy scalars** (int/float/bool/char), **`string`**, and a
closed recursively view-free declared-record class. An admitted record is nonempty, naturally
aligned to at most 8 bytes, has no explicit layout/alignment, and contains Copy scalars,
inline `[P; N]` fields for Copy primitive scalar P (including N=0), `string`,
another admitted record, recursively admitted `Option<T>`, or an owned `array<E>` whose element is
a Copy scalar, `string`, or an admitted record. Options may nest. Arrays whose elements are options
or dynamic arrays remain outside the type representation; other fixed fields, results, sums, tuples,
boxes, resources/refs, raw/function/builder values, empty or cyclic records, explicit
layout/alignment, and every direct or nested view are rejected before construction. A concrete
generic record is tested only after monomorphization; there is no new generic bound or runtime
dictionary.

Fixed primitive fields add no child allocation or Drop obligation. A record whose complete
size is zero retains that exact stride: heap construction/growth allocates no element payload,
push counts initialized values without reading bytes, and freeze returns an array with that
logical length. Counts and bounds remain checked. A complete fixed field can be read as an ordinary Copy value, for example
`shape := values[i].shape`, then indexed or sliced through that local. [Plan232](docs/impl/232-indexed-fixed-field-values.md)
also admits direct independent Copy indexing such as `values[i].shape[j]` by taking the complete
field snapshot before evaluating `j`. Retained indexed-field slices and additional borrowed-payload
admission remain separate. [Plan231](docs/impl/231-fixed-scalar-heap-fields.md) owns heap-field storage.

R78's request for payload-free enum fields remains deferred/PROPOSED; the
closed enum-field exclusion above is unchanged. [Plan 56](docs/impl/56-r77-r83-composition-plan.md) records
the assessment and plan 23's unmet reopening prerequisite. No enum-field
admission, layout, ownership or cleanup change is selected for this batch.

A `string` or Move record element is **moved** into the builder by `push`: its complete source is
nulled, and every reachable string or dynamic-array owner must be free-standing before the growth
side effect.
Bound locals, fresh literals, by-value function results, transparent block tails, value-carrying
`if`/`match`/`else`, and successful `?` unwraps including `map_err(...)?` are complete source forms. Borrowed or
partially projected records, already-consumed arms, type-divergent joins, and arena-owned, mixed, or
path-dependent nested owners reject before push. Reallocation relocates initialized record bytes
without dropping the old byte positions. An unfinished builder recursively drops its initialized
prefix in both stack-local and boxed-header modes. Option Drop visits only `Some`; string arrays
drop every element before their buffer; arrays of Move records recurse through every element.
`build` transfers the same buffer from either mode to the ordinary deeply dropped `array<T>`.
`append` — which bulk-copies a borrowed `slice<T>` — remains Copy-scalar-only. The builder retains
no runtime reflection or self-describing record wire: its nominal element type, interface graph,
and compiler `DropPlan` are the single type/cleanup identity, and two same-shape declarations remain
distinct nominal types.

The region form is the required generalization for ordinary libraries. `out: region` comes from
`arena out {}`. It accepts recursively plain scalars, options, fixed arrays, structs, and
region-valid `str`/bytes views; resources, raw values, functions, and independently owned fields are
rejected. It grows in arena chunks with no hidden heap allocation, then `build()` performs one
documented compacting pass into the exact contiguous arena result. A short-lived view must be copied
first with `clone_in(out)`. It remains one mutable local, though a `borrow mut` helper may push
through it; it is not storable in a shaping-state struct. The heap form above retains zero-copy
freeze.

### core.json

```text
json.decode
json.encode
json.encode_bounded
json.doc
json.scan
```

`decode` and `encode` carry no written type argument: `decode`'s target is the
expected type from context (`u: User := json.decode(d)?`) and `encode`'s is the
type of its value argument — inference recovers both, so Align has no
expression-position type-argument syntax (no turbofish). `scan`'s row type comes
from the binding annotation the same way (`rows: json.scanner<Row> :=
json.scan(view)`). This is the complete surface: there is no `validate<T>`
(decoding and discarding IS validation — one way), no SAX `token` tier (`doc` +
`scan` cover it), and no public `field_table<T>` (a compiler-internal artifact).
`doc` is the schema-unknown tier — see §14.

`json.encode_bounded(value, max_bytes: i64) -> Result<string, Error>` is the owned, fallible sibling
of `json.encode`. It accepts exactly the same typed values, including the shipped flat direct-owned
graph and the accepted recursive owned graph once implemented, and emits exactly the same
declaration-order bytes. `max_bytes` is an inclusive UTF-8
byte ceiling: exact fit succeeds; a
negative ceiling or the first byte beyond it is `Error.Invalid`; no partial string or allocation
beyond the ceiling is exposed. “Canonical” names this one typed encoder, not RFC 8785 sorting or a
schema-unknown dynamic value surface.

`json.scan` accepts only a recursively Copy row: the complete reachable row definition graph must
require no `Drop` under Align's canonical ownership classification. Among rows admitted by the
existing JSON decode schema, a direct or transitive owned `array<T>`, `array<Struct>`, owning option
payload, or owning union payload is rejected at the scanner call with the exact diagnostic:

```text
`json.scan` row type '<row-type-source-spelling>' must be Copy; Move rows need per-row Drop before the scanner can reuse its row slot
```

An unsupported JSON field shape, such as an owned `string` or `array<string>` that fails the existing
schema whitelist, retains that schema diagnostic instead. This is a scanner-only restriction; the
same declaration remains an ordinary valid type and keeps its existing non-scanner JSON behavior.
The placeholder is the declared public local/imported spelling with concrete generic arguments;
internal `$`-mangled and monomorph-interner names never appear. The check is semantic and precedes
input validation, MIR, descriptor construction, and runtime side effects.

The scanner generic boundary is concrete-row-only. Concrete generic monomorphs
such as `Wrap<i64>` remain eligible after row resolution, and ordinary generic
calls use the expected-return propagation rule owned by
`align_sema::Checker::check_generic_call`; numeric `IntVar`/`FloatVar` retain
their deterministic `i64`/`f64` defaults. An unresolved `Wrap<T>` /
`json.scanner<Wrap<T>>` type argument inside a generic function retains the exact
resolver diagnostic `instantiating a generic struct with a type parameter
('Row<…>' inside a generic function) is not supported yet`. That unresolved-row
capability is a separate compiler prerequisite, not an implied scanner surface.

A struct field may itself be a `Struct`: `decode` recurses into the nested object
and `encode` renders it back, so a nested record round-trips in declaration order
(unknown keys are still skipped at every level, and nested `str` fields stay
zero-copy views into the input). A field may also be an `Option<T>` (payload
scalar / `str` / nested struct): decode maps a missing key or JSON `null` to
`None`, a type mismatch to `Err`, and a present value to `Some`; encode **omits**
a `None` field entirely (never `"k": null`), so `decode(encode(x))` round-trips.
A non-`Option` field still errors when its key is missing — optionality is
declared in the type, never inferred. The Decode schema admits scalar, borrowed-
`str`, and nested-struct Option payloads, including the currently admitted
`Option<Move-struct>` shape. Ordinary decode, encode, and scope Drop preserve
that admitted shape; a known partial-error cleanup defect after a later required
sibling fails is a separate ownership request. The scanner-only Copy restriction
does not narrow ordinary JSON behavior.
A field may also be an owned
`array<Struct>` (the `messages: array<Message>` shape): decode parses the JSON
array into an owned array-of-structs in the field (freed by the struct's drop),
and encode renders it back — so a full nested/array/optional record round-trips.
The array element struct may itself be Move; its elements are deep-dropped. The shipped direct-owned
route admits a flat `array<string>` field. The accepted Request 13 route admits owned text through
its separately reviewed recursive record graph; top-level owned AoS selection remains separate. A
`soa<Struct>` stays primitive/`str` columns.

### Union (Sum-Type) Mapping

A JSON `oneOf` maps to an Align sum type, discriminated by the value's **shape
class** — `Str` / `Number` / `Bool` / `Object` / `Array` — an O(1) dispatch on the
first structural byte, no backtracking:

```align
Content { Text(str), Parts(array<Part>) }
Message { role: str, content: Content }    // "content": "hi"  OR  "content": [ ... ]
```

A union-decodable sum type must have every variant carry exactly one payload, and
the payload shape classes must be **pairwise distinct** — two object-payload
variants (or `i64 | f64`, both `Number`) are a compile error. `null` is not a
class: absence belongs to `Option` (`Option<Content>` composes). Encode writes the
live variant's payload **bare** (no wrapper key), so the mapping round-trips by
construction. Distinguishing object-vs-object by a tag field (`{"type": …}`) is
expressed as a single struct with `Option` fields, not a second discrimination
rule.

### Document View (schema unknown)

When the shape is not known at compile time, `json.doc` parses the input once into
an arena-backed structural tape and navigates it by zero-copy views — the
schema-unknown tier that complements typed decode (never a competing way to read
typed data). Parsing is fallible (`Result` — malformed input is an `Err`);
navigation after it is **total**: `get`/`at` always return a `json.doc`, and a
missing member / out-of-range index yields a doc whose `kind()` is `Missing`,
which propagates through further navigation — absence surfaces once, as `None`
from the leaf `as_*` accessor, never as per-step unwrapping (`?` is Result-only):

```align
arena {
  d := json.doc(body)?                    // Result<json.doc, Error>
  model := d.get("model").as_str() else ""
  text := d.get("choices").at(0).get("message").get("content").as_str()
  n := d.get("choices").len()             // 0 on a non-array/object
  k := d.key(0)                           // Option<str> — objects as data (ordered)
  parts := d.get("items").elems()         // slice<json.doc>: one materialized level
}
```

`kind() -> json.kind { Object, Array, Str, Number, Bool, Null, Missing }`
distinguishes JSON `null` from absence when the caller cares; both make every
`as_*` return `None`. Everything is a borrowed view region-tied to the input and
the arena. There is no heap value tree: no per-node allocation, no map type —
keys-as-data is `key(i)` + `at(i)` over an object's ordered members. The one
allocating accessor is `as_str()` on an escape-bearing string (unescapes into the
arena, bulk-freed).

### Streaming (larger than memory)

`json.scan` streams NDJSON or a top-level array as typed rows without
materializing the whole input; the row type comes from the binding annotation and
the scanner is a pipeline source (row views borrow the current chunk and die with
the stage). The row must be recursively Copy because the scanner reuses one row
slot without per-row `Drop`:

```align
rows: json.scanner<Event> := json.scan(view)
total := rows.where(.active).pay.sum()?
```

### core.template

```text
template          // shipped plain scalar formatter
html              // deferred language form; implemented pkg.template is a separate opaque builder
json template     // deferred; json.encode owns shipped JSON formatting
raw               // no expression form; implemented only as pkg.template's explicit append function
```

### core.hash

Hash for non-cryptographic use. One canonical mixer (`wyhash`) over a **byte view** — `str` or
`slice<u8>` (`bytes`). There is no `Hash` trait; you hash bytes, not arbitrary values.

```text
hash64(data)  -> u64           // data: str | slice<u8>
hash128(data) -> (u64, u64)    // 128-bit result as a tuple (no u128 type)
```

Deterministic for a given input within a build (fixed seed). **Non-cryptographic**: not
DoS-resistant, not a stable on-disk/wire format, not for security. Cryptographic hashes are in
std.crypto.

### core.test

A private top-level test declaration consists of the contextual word `test`, one ordinary string
token, and a block. Only item-position `test` followed by a string commits to this declaration;
`test {}` and `pub test {}` remain keyword-less type declarations, while `pub test "..." {}`
rejects visibility on a test. A test creates no callable name or public interface entry. The decoded name is
nonempty, at most 256 UTF-8 bytes, contains no C0/C1 control (U+0000..U+001F or
U+007F..U+009F), and is unique within its module.
The canonical test id is the canonical module path, `::`, and that name. An entry source uses its
declared module path, or `main` only when it omits a module declaration. If such an entry imports a
source that explicitly declares `module main`, loading rejects before catalog construction with
`default entry module 'main' conflicts with imported module 'main'; declare the entry module
explicitly`; an explicitly declared entry path uses the ordinary duplicate-module rule. Only tests
in the explicit entry/import closure exist for a command.

The body is checked as a compiler-private zero-parameter function returning
`Result<(), core.Error>`. Completing its written Unit block supplies one documented `Ok(())` tail;
ordinary `?` and explicit Err returns use the existing error model. Normal completion and Err run
ordinary cleanup, while the existing hard-error, abort, and successful-exec behavior is unchanged.
Tests are Impure and are not callable or exported.

Semantic formation closes and freezes the complete ordinary-source program before checking test
bodies. Test roots and every helper, monomorph, nominal or interned type, static descriptor, and
native capability generated only by tests append to a separate test overlay. Production consumers
validate the complete checked result but can select only the frozen prefix; test consumers select
the validated prefix-plus-overlay closure. A test-only edit cannot reorder or mutate production
identities or artifacts. Database Query/command constructors remain restricted to ordinary named
top-level descriptor functions, so they are always prefix-owned; a test can use one but cannot form
an overlay database descriptor. `alignc test` consumes the same prepared metadata offline.

Before cache lookup, native-capability collection, object generation, or harness allocation,
`alignc test` walks the validated catalog-root call graph in catalog order, then dependency-edge and
structural HIR order. Direct/imported calls, function-value targets, lifted callbacks/destructors,
and concrete generic monomorphs are all reachability edges. A reachable
`process.command` constructor rejects with
`process.command is not available from test code; run the external process in an owner test`; a
shared site is diagnosed once at its first root. An unreachable production helper containing that
constructor remains valid, stays in the frozen prefix, and may retain ordinary runtime selection
in inert object code, but has no executable edge from the harness or a catalog root. The first
capability provides no dynamic command supervisor or containment channel.
Other settled process operations retain their row process-group behavior.

`import core.test` admits exactly the qualified standalone assertion statements
`test.expect(condition)` and `test.expect_eq(left, right)` within the lexical test body and its
ordinary nested blocks, excluding lambdas. The first requires exact bool. The second reuses the
ordinary `==` admission/type rule, additionally requires that comparison to return exact bool, and
evaluates left then right once. Vector/mask equality returns a mask and is therefore rejected rather
than implicitly reduced. The ordinary parser may represent a final assertion before `}` as a block
tail; test-context checking consumes it as the final statement only at root completion or when the
enclosing block/control expression is itself a statement. Every value edge rejects, even when its
consumer expects Unit. A false assertion identifies the canonical test id and one-based call
location, then follows the test's Err cleanup edge with
`Error.Invalid`; operand values and source text are not formatted or reflected.

`alignc test <entry.align>` checks the explicit module closure, links one private test executable,
and runs the deterministic dependency-first/source-order catalog sequentially, one fresh process
group per test. It requires no user `main` and never invokes one automatically. A compiler-owned completion record
written only after a normal selected-test return prevents exit, exec, abort, or a crash from
impersonating success. Each catalog row has a default 60-second deadline from pre-spawn through
launch, execution, group signalling, capture drain, and direct-child reap (configurable through
bounded `--timeout-ns`) and an independent bounded stdout/stderr capture (default 1 MiB each,
configurable through bounded `--max-output-bytes`). Harness timeout/output before its fixed
acknowledgement is infrastructure failure. The parent control endpoint is nonblocking before spawn,
and both capture read endpoints are nonblocking too, so every control/stdout/stderr drain returns to
deadline processing when its queue is empty. Immediately after CLI validation and before source or
artifact work, the driver snapshots one native suite working directory; failure is
`alignc: test runner working directory failed (os error <signed-i32>)`. Every child uses that same
snapshot. Its spawn actions install the cwd, replace fd 0 with `/dev/null`, fd 1/2 with capture, and
fd 3 with control, then close every fd numbered 4 or above; no ambient parent descriptor survives.
Every verified
terminal path signals the pinned child process group and then its still-unreaped direct PID before
reaping; SIGHUP, SIGINT, SIGQUIT, and SIGTERM receive bounded graceful cleanup. One lock-free
`Idle/Writing/Selected/WritingPending` state gives each raw report write an exclusive permit; a
signal during one permitted syscall selects after its complete/partial prefix and prevents every
later syscall. Each installed handler preserves the interrupted thread's exact `errno` across every
arbitration and self-pipe path. The runner retains its signal controller while writing the final
summary, then
blocks and rechecks those signals and invokes raw `_exit(128 + signal)`. The resulting statuses are
129/130/131/143 and are observed as `WIFEXITED`, never as re-raised `WIFSIGNALED`; restored prior
handlers cannot change terminal output. Passing output is suppressed; a failure replays only that test's
bounded evidence. A fully passing suite therefore emits one summary line regardless of test count.
A zero-test command reports `alignc: no tests found` and builds no artifact. The generated harness
alone owns literal `main`; every permitted source-main ABI uses the existing encoded internal
identity and no ordinary main wrapper is emitted. Four exact compiler-private runtime functions own
launch receive, fd close-on-exec, acknowledgement, and completion encoding/send. Test target,
profile, and runtime-LTO options reach both unit and harness objects; jobs/cache statistics and
timeout/output and suite cwd terminate at scheduling/diagnostics and runner state. After link and
before signal-controller acquisition, every whole/per-unit/harness build-stage owner completes
ordinary cleanup; only the final executable stage enters the runner. The exact grammar, bounds,
record bytes, validation order, ownership, cache identity,
reporting bytes, exclusions, and acceptance matrix are in `docs/impl/core-design/test.md`.

Production commands parse and type-check test declarations, validate the prefix/overlay partition,
and consume only the frozen production prefix for MIR, link capabilities, interfaces, and
executables. This excludes the complete test-generated closure from `explain-opt` located
MIR/remarks. All source-formable database descriptors are ordinary production declarations, so
`db prepare` needs no test option and prepares the same metadata that tests consume offline. The
prefix-only selector applies to one-shot/watch, whole/per-unit, ThinLTO, and PGO production routes.
A test-only edit may miss the source-keyed frontend cache but leaves the production
span-erased semantic HIR projection, semantic descriptor projection, MIR codegen graph, object key,
link inputs, and executable bytes unchanged. Current HIR/descriptor spans and located metadata may
shift after an earlier test edit and do not enter production codegen identity. The semantic
projection records each expression's ownership fact in structural order and every non-location
descriptor field, so omitting spans cannot create an ownership-sensitive memo collision. Test
compilation uses a separate versioned cache domain.

`align-repl` parses the same contextual top-level declaration but rejects an entire submitted entry
containing any formed test before replacement resolution, session mutation, compilation, or
execution. Its exact diagnostic is
`error: test declarations are not available in align-repl; use 'alignc test <entry.align>'`;
existing entries, the next ordinal, retained checked state, and the output snapshot remain
unchanged.

---

## 18.2 std

`std` is the boundary for OS services and reusable application mechanisms that do not belong in
language-intrinsic `core` (for example encoding and regex). An import makes that dependency explicit;
only the individual module's contract determines whether it performs OS I/O.

```text
std.io
std.fs
std.path
std.os
std.process
std.shm
std.env
std.time
std.net
std.cli
std.log
std.encoding
std.regex
std.xml
std.compress
std.rand
std.crypto
std.http
```

### I/O design principles

`std.io` / `std.fs` / `std.path` / `std.env` / `std.time` (M9) are built on four rules:

- **One concrete type, not a trait.** Align has no traits/comptime polymorphism, so `reader` and
  `writer` are concrete, builtin **Move** types — each owns exactly one fd, and `Drop` closes it.
  The polymorphism lives in how one is *constructed* (`fs.open`, `io.stdin`, `io.stdout.buffered()`,
  …), not in the type: one type, many constructors — "one way."
- **Read = view or explicit owned; write = sink.** A read fills a caller-owned `mut buffer` (no
  hidden allocation) or, for a whole file, returns an explicit owned value. A write always appends
  into a sink (`writer` / `builder`) — never a hidden allocate-and-return.
- **Mechanism may be hidden; cost class may not.** Which syscall serves a read/write/copy is an
  implementation choice, not a language contract — hiding the *mechanism* doesn't violate "nothing
  hidden" (that principle governs allocation / errors / effects / parallelism / `unsafe`, not
  syscall selection). What must stay visible **in the spec** is the **cost class**: `io.copy` is
  documented `O(buffer)` memory, never `O(file size)`.
- **Implementation follows the `core.json` precedent.** Each of these modules is Rust runtime
  (`align_rt_*`) + sema builtin dispatch + a required `import`, exactly like `core.json` — not yet
  Align-over-FFI library code. "`std` as a real library" stays a Future item (`docs/open-questions.md`
  "Transparent zero-copy I/O"), not this milestone's job.

### Error mapping (all of std)

Recoverably fallible `std` functions return `Result<T, Error>` (the builtin `Error` sum type,
§4 "Result"/`open-questions.md` "Error type design"). An absence-only query may return `Option<T>`, and an
operation specified as total returns its value directly. Programmer errors abort rather than
returning `Error`. A failing syscall in a `Result`-returning operation maps its `errno` through
**one fixed table**, the same everywhere — not a per-module ad hoc mapping ("one way"):

```text
ENOENT           -> Error.NotFound
EACCES, EPERM    -> Error.Denied
EINVAL           -> Error.Invalid
(anything else)  -> Error.Code(errno)
```

`Error.Timeout` is **not** part of this errno table — an `ETIMEDOUT` from an unrelated syscall still
maps to `Error.Code`. `Timeout` is produced only where a deadline is enforced explicitly (a
`std.process` run's `timeout_ns`; the `std.http`/`std.net` I/O timeouts), so a caller can tell "the
operation timed out" apart from any other failure.

### std.io

```text
reader
writer
file      // random-access block read+write handle (offset-addressed; no cursor / no seek)
stream    // surface not yet specified
```

```text
io.stdin                    -> reader
io.stdout                   -> writer
io.stderr                   -> writer
io.stdout.buffered()        -> writer   // buffering is a writer, not a separate type — "one way"
r.read(b: mut buffer)       -> Result<i64, Error>   // fills b up to its capacity, overwrites b's len;
                                                     // returns bytes read, 0 = EOF
r.buffered()                -> reader   // upgrade a reader to carry a lookahead (the read dual of the
                                        // buffered writer); consumes r, yields a buffered reader over
                                        // the same fd. Required before read_line.
r.read_line(b: mut buffer)  -> Result<i64, Error>   // (buffered reader only) fills b with the next line
                                                     // BODY, terminator already stripped (b.len() = body
                                                     // length); returns bytes consumed incl. terminator,
                                                     // 0 = EOF. b GROWS as needed (up to a 64 MiB body
                                                     // cap -> Error.Invalid).
bytes.as_str()              -> Result<str, Error>   // validate UTF-8, yield a zero-copy str VIEW of the
                                                     // same bytes (region-bound); Error.Invalid on bad
                                                     // UTF-8. The one bytes->text path.
w.write(x: str | bytes | builder) -> Result<(), Error>
w.flush()                   -> Result<(), Error>
w.sync()                    -> Result<(), Error>   // explicit flush, then native file sync
io.copy(r: reader, w: writer) -> Result<i64, Error>   // returns bytes transferred; memory is always
                                                       // O(buffer), never O(file size)
f.pread(b: mut buffer, off: i64)  -> Result<i64, Error>   // one positionless read at off into b's
                                                          // window; returns the actual count, 0 = EOF
f.pread_into(b: mut buffer, destination_offset: i64, length: i64, file_offset: i64) -> Result<i64, Error>
f.pwrite(data: bytes, off: i64)   -> Result<i64, Error>   // writes ALL of data at off (loops to full);
                                                          // returns the full len; past-EOF extends
f.len()                           -> Result<i64, Error>   // live fstat (not cached)
f.sync()                          -> Result<(), Error>   // explicit native file sync
```


`f.read_at(offset: i64, destination: slice<u8>) -> Result<i64, Error>` reads
synchronously into an initialized writable byte view. The File receiver is a
bound local shared borrow; the destination is a bound exclusive view, including
existing fixed-array coercion and `borrow mut`/`out` helper parameters. Bind a
subrange to select a window. Operands evaluate once left to right; later operands
cannot invalidate completed native owners. Negative offset/length, unrepresentable
length, nonempty null, address overflow and File-shell overlap are Invalid before
I/O. File/destination pointer admission precedes descriptor access; a negative fd
is Invalid even for zero length. Valid zero length performs no syscall. One pread
retries only EINTR, preserves the cursor and uses the existing errno mapping.
Success returns the actual prefix count, including short reads and EOF zero;
bytes beyond that prefix remain unchanged. Admission failures/zero/EOF preserve
bytes; native Err may alter bytes inside the selected window and yields no valid
count. Bytes outside the window and full initialization always survive. No Align
allocation, resize, initialization, copy, address retention or descriptor rebind
occurs. File, view and owner generation survive Ok/Err; every call expires earlier
overlapping byte-validation observations. The unsafe producer must already have
initialized the whole range. `pread_into` remains the owning Buffer operation
that may extend initialized length. Plan244 fixes the complete contract.

`f.pread_into(b, destination_offset, length, file_offset) -> Result<i64, Error>`
reads directly into a selected range of the existing buffer. The receiver is a
bound File and `b` a bare mutable local, including an exclusive helper parameter.
All three scalar arguments are i64 with no defaults. Negative arguments,
a destination beyond initialized length, or a requested range beyond published
capacity return Invalid before I/O, even for zero length or EOF. No hole is
published: successful length is max(old length, destination offset + actual
count). Bytes outside the actual written range survive; short counts and zero
EOF return directly, and EOF/error preserve initialized length. A validated zero
request performs no syscall. EINTR alone is retried; other native failures use
the fixed errno table. Capacity and payload address stay unchanged, with no
allocation, reserve, resize, clone or implicit zero fill. Both owners are borrowed
only for the call. Existing whole-buffer generation invalidation applies even
to zero/error paths. Later eager operands cannot move or replace already loaded
File/Buffer inputs; their reservations end at the completed scalar operation.
Use explicit `buffer.filled` for initialized random-write positions (plan 89).

Every native operation that fills a `buffer` (`read`, `read_line`, `pread`, `pread_into`, `recv_from`, and
`crypto.random`) requires a bare source local declared with `mut`. Bind a temporary first; passing
an immutable local or an expression directly is rejected before the operation is formed. This keeps
the mutation, address stability, and ownership boundary explicit.

`file` is the offset-addressed handle: `fs.create_rw` / `fs.open_rw` grant read+write access;
`fs.open_ro` opens an existing path read-only for bounded random reads without a whole-file mmap.
Every access carries an explicit `off` — there is **no cursor and no `seek`** (a settable cursor is
hidden mutable state). A **negative** offset in `pread`/`pwrite` is a programmer bug and **aborts**, before any
access-mode check. `pwrite` on a read-only descriptor returns `Error.Denied`, including empty data;
the runtime queries the descriptor's access mode rather than storing a second capability flag. `file` is Move (owns its fd, `Drop` closes it) and structurally
single-threaded (no `par_map`/`spawn` capture); it never rides an aggregate other than its
constructor's `Result<file, Error>`.

`f.sync() -> Result<(), Error>` and `w.sync() -> Result<(), Error>` are Impure,
zero-argument, nonconsuming operations on the existing File and writer. Writer sync first
performs the existing flush; a flush error clears its accumulator as before and prevents the
sync request. A successful flush leaves the accumulator empty with capacity retained. File has
no buffer. Both then issue exactly one `fsync(fd)` on Linux or `fcntl(fd, F_FULLFSYNC)` on macOS,
including read-only File descriptors and empty writers. Native failures use the fixed errno
table; sync is not retried on EINTR and has no weaker fallback. The owner stays usable after
success or error. Existing stable receiver, dependent lifetime, Move and Drop rules remain;
no allocation, retained view, descriptor duplication or implicit Drop sync is added.

Success reports the native filesystem/device completion: Linux synchronizes file data and
associated metadata; macOS additionally requests a device-cache flush. It depends on native
support and truthful completion, and promises neither arbitrary power-loss survival nor
parent-directory entry durability, multi-file atomicity, other handles' buffered bytes,
later/concurrent writes or remote-filesystem durability. A tmpfs success has no persistent
backing-store guarantee. No directory sync is performed (plan 86).

`reader`/`writer` are the concrete Move types from "I/O design principles" above. `io.copy`
dispatches on fd kind internally (a portable fixed-buffer loop is the v1 / reference
implementation; a `sendfile`/`splice`/mmap fast path may follow, validated against that loop,
without changing this signature — `docs/open-questions.md` "Transparent zero-copy I/O").

**v1 restriction (temporary implementation limit, not a design choice):** an **owned** handle —
`reader` / `writer` (from `fs.open` / `fs.create`) or a `buffer` — must be bound to a local before a
method is called on it: `w := fs.create(p)?` then `w.write(d)?`, not `fs.create(p)?.write(d)?`; `b
:= buffer(n)` then `b.bytes()`, not `buffer(n).bytes()`. An unbound owned handle never runs its
`Drop`, which silently loses a buffered `writer`'s output, leaks a `reader`'s fd, and leaves a
`buffer`'s `.bytes()` slice dangling. The **unbuffered** borrowed standard streams (`io.stdin` /
`io.stdout` / `io.stderr`) own no fd and hold no buffer, so they may be used inline (chained method
call, or passed to `io.copy`) directly. A **buffered** std writer (`io.stdout.buffered()`) is
subject to the same rule as an owned handle: it accumulates bytes that reach the OS only on
`flush`/`Drop`, so it must be bound to a local (`w := io.stdout.buffered()` then `w.write(d)?` /
`io.copy(r, w)?`) — an unbound temporary would silently drop its tail chunk. This restriction lifts
once Move *temporaries* get a `Drop`.

**Streaming line reads.** Line reading needs *lookahead* (bytes past a `\n` must survive to the next
call), so it is built explicitly rather than hidden on the raw handle: `r.buffered()` is the read dual
of the buffered `writer` (one type, many constructors), and `read_line` is a **buffered-reader-only**
method — a sema error on an unbuffered reader. On a buffered reader every `read`/`read_line` drains the
lookahead before touching the fd (a `read` after a `read_line` sees the retained surplus, never
fd-fresh bytes). `read_line` fills `b` with the line **body**, its terminator already stripped: exactly
one `\r?\n` is removed (a lone `\r` is *not* a terminator; a BOM is *never* stripped — no hidden
transformation, so `json.decode` fails on line 1 if a BOM is present and stripping it is the consumer's
call), so `b.len()` is the body length and the return is the bytes consumed including the terminator (`0`
= EOF, an empty line returns `1` with body length `0`, a final unterminated line returns its bare
length). **Growth asymmetry:** unlike `r.read`, which caps at the buffer's capacity, `read_line`
**grows** `b` as needed — a line has no caller-chosen bound — up to an inclusive 64 MiB stripped-body cap (`Error.Invalid`
beyond it). Admission precedes each output append. One possible CR terminator is held without
allocation across refills, so exact-cap CRLF lines are independent of refill boundaries. Existing
larger reservations and allocator spare are retained; the cap bounds body length, not total
reserved memory (plan 102). The canonical loop
starts with `mut buf := buffer(4096)` and is `loop { n := r.read_line(buf)?; if n == 0 { break };
line := buf.bytes().as_str()?; … }`. The output must be that bare `mut` local. A
per-iteration line view (`buf.bytes()` / its `as_str`) borrows the buffer generation. The next
`read_line` overwrites or grows that storage, and the compiler rejects subsequent use of the old
view. Use `.clone()` before the next read when an independently owned line must be retained.

`bytes.as_str()` is the one validating bytes→text boundary op (the zero-copy **view** counterpart of a
copying `bytes`→`string` conversion): it checks the bytes are UTF-8 and returns a `str` view of the same
storage, region-bound through the receiver — a view of `buf.bytes()` stays pinned to the buffer, so it
cannot escape past the buffer's `Drop`. It works on any `bytes` (`slice<u8>`) value, not just a buffer's.

### std.fs

```text
fs.read_file(path: str)      -> Result<string, Error>
fs.read_file_view(path: str) -> Result<str, Error>
  // an mmap view: requires an enclosing arena — the region is bound to the arena, munmap runs at
  // arena end (the same shape as M3's heap.new requiring an arena). Escapes the region via .clone().
fs.read_bytes_view(path: str) -> Result<bytes, Error>
  // the binary sibling of read_file_view: the same arena mmap (regular-file fast path, owned-copy
  // fallback for special / zero-length files, munmap at arena end) minus the UTF-8 validation, so a
  // binary asset (a GGUF model, a packed index) maps zero-copy as a `bytes` (slice<u8>) view that a
  // `str` view would reject. Same arena region rule — the view cannot escape the arena.
fs.write_file(path: str, data: str | bytes | builder) -> Result<(), Error>
fs.open(path: str)   -> Result<reader, Error>
fs.open_regular(path: str) -> Result<reader, Error>
fs.create(path: str) -> Result<writer, Error>
fs.create_exclusive(path: str) -> Result<writer, Error>
fs.rename_no_replace(source: str, destination: str) -> Result<(), Error>
fs.open_beneath(root: str, relative: str) -> Result<reader, Error>
fs.open_beneath_single_link(root: str, relative: str) -> Result<reader, Error>
fs.create_exclusive_beneath(root: str, relative: str) -> Result<writer, Error>
fs.create_private_temp_dir(prefix: str) -> Result<string, Error>
fs.remove_empty_dir(path: str) -> Result<(), Error>
fs.create_rw(path: str) -> Result<file, Error>   // O_RDWR|O_CREAT|O_TRUNC — a fresh random-access file
fs.create_rw_exclusive(path: str) -> Result<file, Error>   // atomic exclusive random-access create
fs.open_rw(path: str)   -> Result<file, Error>   // O_RDWR, must exist — in-place update (see std.io `file`)
fs.open_ro(path: str)   -> Result<file, Error>   // O_RDONLY|O_CLOEXEC, must exist — bounded random reads
fs.open_ro_regular(path: str) -> Result<file, Error> // same-descriptor regular admission
fs.create_dir(path: str) -> Result<(), Error>
fs.is_dir(path: str) -> Result<bool, Error>
fs.exists(path: str) -> bool
fs.remove(path: str) -> Result<(), Error>
fs.read_dir(path: str) -> Result<array<string>, Error>   // v1: owned strings
```

`fs.create_rw_exclusive` performs one native O_RDWR|O_CREAT|O_EXCL|O_CLOEXEC|O_NOFOLLOW
open with mode 0644 subject to umask. Any occupied final entry, including a directory,
live or dangling symlink, FIFO or device, returns Code(native EEXIST) without opening,
following, truncating, replacing or removing it. Parent resolution is ordinary, with no
exists/stat preflight, parent creation or emulation. Empty, invalid UTF-8 and embedded-NUL
paths return Invalid before filesystem work; missing parents return NotFound, permission
failures Denied, and remaining failures use the fixed errno table. The path is borrowed
only during the call, including implicit string borrowing. An ephemeral native path copy
and the existing File shell allocate; no buffer or mmap does. The Impure result is the
same Move file with unchanged methods, ownership and Drop. Drop closes without removing
the created entry; partial files remain for explicit cleanup. On the existing local
ext4/tmpfs Linux and APFS macOS acceptance floor, competing exclusive creators have one
winner. No parent confinement, path stability, rollback, transaction or durability is
added (plan 85).

`fs.open_ro` uses ordinary path resolution, including symlinks and relative paths. It never
creates, truncates or extends. The call borrows UTF-8 path bytes only until open completes; an
embedded NUL returns `Error.Invalid` before filesystem work. Empty paths keep the ordinary OS
mapping. Missing paths return NotFound, permission failures Denied, invalid paths Invalid, and
other failures Code(errno) through the fixed table. It allocates the existing native handle shell
and ephemeral NUL-terminated native path, with no read buffer or mapping. The result is the same
owned `file` and retains no path lifetime. The M12 deferred non-mmap random-read trigger is met by
align-llm's read-only model, transcript and KV inputs (plan 84).

`fs.open_ro_regular(path: str) -> Result<file, Error>` is the Impure Linux/macOS
constructor for positional reads of an admitted regular file (plan 185). It shares
`open_regular`'s ordinary path resolution and exact descriptor admission: one
O_RDONLY|O_NONBLOCK|O_CLOEXEC open, fstat regular-kind check, F_GETFL and F_SETFL
clearing O_NONBLOCK, then publication of that same descriptor as the existing Move
File. Directories, devices and FIFOs return Invalid without waiting for a FIFO
writer. No pathname pre-stat or reopen is used. UTF-8/NUL validation precedes
filesystem work; empty paths and native errors keep their existing mapping.
Each admission syscall retries EINTR; failure closes an acquired fd once and
preserves the primary error. Only transient native path storage and the existing
File shell allocate. The borrowed path is not retained. Existing positional
methods, short reads, EOF, read-only pwrite denial and Drop apply unchanged.
Path replacement cannot switch the descriptor after admission; content stability,
path confinement and remote-filesystem interruptibility are not promised.

`fs.create_exclusive` creates one new regular file entry with the native
exclusive-create operation (`O_CREAT|O_EXCL`, plus close-on-exec and final
component no-following on the accepted Unix targets). An occupied final entry
—including a regular file, directory, symlink, FIFO, or device—returns
`Error.Code(native EEXIST)` and is never opened, truncated, replaced, or
removed. The returned value is the existing owned `writer`; its `Drop` closes
the descriptor and does not remove the file. A failed write or flush may leave
a partial file for the caller to remove explicitly. The path is borrowed only
for the call: it must be non-empty, valid UTF-8, and contain no NUL, and the
runtime uses an ephemeral bounded NUL-terminated copy without lexical
normalization or hidden parent checks.

`fs.rename_no_replace` performs one native no-replace directory-entry rename
(`renameat2(..., RENAME_NOREPLACE)` on Linux or
`renameatx_np(..., RENAME_EXCL)` on macOS). It succeeds only when the
destination entry is absent; an occupied destination returns
`Error.Code(native EEXIST)` and is not followed, removed, or replaced. The
source is moved as an entry, so a source symlink or special file is not opened
or inspected first. Missing source, cross-device, unsupported-volume, parent,
permission, and other failures use the fixed errno table above. The operation
does not emulate across filesystems, promise crash durability, or roll back a
previous operation. Both borrowed paths are validated and marshalled in
source-before-destination order before the native call; a checked `len + 1`
capacity overflow is `Error.Invalid`, while actual allocation failure follows
the language's terminal OOM policy.

These operations are independent primitives, not a pair transaction. A
consumer that publishes two artifacts must close both writers, recheck both
final paths, rename result then evidence, and explicitly clean only its own
temporary or already-published paths. The consumer owns any single-writer and
trusted-path precondition; `std.fs` does not classify filesystems or provide a
hidden cleanup lock.

`fs.open_beneath` and `fs.create_exclusive_beneath` are separate retained-root constructors. The
root may be absolute, relative, exactly `.`, or exactly `/`; the second argument is a non-empty
strict relative path. Both reject empty, `.` or `..` components, validate both complete inputs
before filesystem access, retain and walk directory descriptors without following root or
intermediate symlinks, and never change process cwd or install a global root. `open_beneath`
observes and opens the final entry without following it, requires the same regular-file identity
before and after open, reads no byte in the constructor, and returns the existing owned `reader`.
`create_exclusive_beneath` performs one exclusive no-follow create from the retained final parent
and returns the existing owned `writer`; every occupied final entry remains unchanged. Missing,
denied, invalid/symlink/type, and other native failures use the fixed `Error` mapping. Both paths
are borrowed only for the call; checked copy overflow is `Error.Invalid`, actual OOM is terminal,
and all temporary path storage and directory descriptors are released on recoverable exits. The
operations add no public directory handle, metadata API, canonical path, sandbox, parent creation,
rollback, durability, or multi-file transaction. A same-final open/create pair has no implicit
exclusion or snapshot: open returns `NotFound` if it observes absence, or may acquire the newly
created regular inode while the writer is still live. An immutable-input consumer must reject that
overlap itself.

`fs.open_beneath_single_link` is a distinct retained-root reader constructor for callers that must
also reject hard-link aliases. It preserves `open_beneath`'s complete grammar, validation order,
no-follow traversal, regular-file and device/inode revalidation, ownership, cleanup, and error
mapping. Immediately before constructing the reader, it checks `st_nlink` from the existing `fstat`
of that same opened descriptor and succeeds only when it is one; zero or more than one link is
`Error.Invalid`. It returns the existing owned `reader`, reads no byte, and exposes no descriptor or metadata. The
predicate certifies that opened inode at that observation point; it does not prevent a later link or
content mutation. `fs.open_beneath` remains unchanged and continues to permit multiply linked files.

`fs.create_private_temp_dir` accepts a 1..=64-byte ASCII filename prefix whose first byte is
alphanumeric and whose remaining bytes are alphanumeric, `_`, or `-`. It ignores application
environment and path input: Linux uses `/tmp`, while macOS uses the platform
`_CS_DARWIN_USER_TEMP_DIR`. It canonicalizes only that platform-owned spelling before validating
and walking the canonical root without following symlinks; this consumes macOS's terminal slash and
`/var` compatibility spelling so the returned path works with retained-root APIs. It appends `-`
plus 32 lowercase hexadecimal digits from 128 fresh OS-CSPRNG bits and atomically
claims one absent leaf with mode `0700` (the umask may narrow it). It retries only an `EEXIST`
collision, at most 128 candidates, and returns the owned absolute path. All result allocation
precedes the first create, so no recoverable failure or terminal allocation failure can leave a
directory or publish a partial path. Interrupted random reads retry, a negative random-source
failure keeps the fixed native-error mapping, and an impossible zero-progress read is
`Error.Invalid` without consulting stale `errno`.

`fs.remove_empty_dir` is the non-recursive cleanup companion. It accepts one absolute strict path,
retains and revalidates every ancestor and the final directory without following symlinks, then
uses one descriptor-relative `unlinkat(..., AT_REMOVEDIR)` while the parent and final descriptors
remain live. Only the empty directory named at that syscall is removed; files, symlinks, special
entries, and nonempty directories remain. The syscall is the final-name/type/emptiness
linearization point. Linux and macOS cannot unlink an already-open directory by descriptor, so an
empty-directory substitution after the last identity check is outside the descriptor-bound claim;
for the intended constructor result, other users and accidental sharing are excluded by the
platform root and `0700`, while a hostile same-OS-identity process is outside this boundary.

Any read that yields a `str`/`string` (`read_file`, `read_file_view`, and a decoded `str` from `json.decode`) validates the bytes as UTF-8 — `str` is always valid UTF-8 (§7, §12), so non-UTF-8 content fails with `Error.Invalid`; read binary zero-copy with `read_bytes_view` (a `bytes` mmap view, no validation) or into an owned buffer with `reader.read(buffer)` — `bytes`/`buffer` carry no UTF-8 invariant. `read_bytes_view` shares `read_file_view`'s v1 limitations: special / zero-length files fall back to an owned arena copy (not zero-copy), and concurrent truncation of a mapped file can raise `SIGBUS` (no handler is installed — a process-global signal handler is the hidden side effect Align forbids). For the same reason `read_dir` **excludes** any directory entry whose name is not valid UTF-8 (it cannot be a `string`, and is unreachable through a `str` path regardless).

### std.path

```text
path.join(a: str, b: str) -> string
path.base(p: str) -> str   // zero-copy substring view of p — the existing str-view region rule
path.dir(p: str)  -> str   // ditto
path.ext(p: str)  -> str   // ditto
path.normalize(p: str) -> string
```


### Ordinary directory creation and type observation

`fs.create_dir(path: str) -> Result<(), Error>` creates exactly one directory.
It requests Unix mode 0777 filtered by the existing process umask and native ACL
policy, without changing umask or creating missing ancestors. An existing entry
of any kind is an error, including an existing directory or symlink.

`fs.is_dir(path: str) -> Result<bool, Error>` follows ordinary path/symlink
resolution. A successful directory metadata observation returns true; a successful
other-kind observation returns false. Missing, denied, non-directory-ancestor,
broken-link, loop and other query failures remain errors. This observes type,
not writability, stable identity or future access.

Both require `import std.fs`, are Impure, take one required path and retain no
input. Owned strings auto-borrow as str. Reject empty paths, embedded NUL and
invalid UTF-8 before filesystem I/O. Relative paths use the current cwd; dot,
dot-dot, repeated and trailing separators have ordinary OS semantics. No path
normalization, environment expansion, recursion, caching or cwd mutation occurs.
Native path marshalling may allocate proportional to the explicit path; OOM keeps
the normal hard-error policy. Errors use the existing errno mapping, including
Code(EEXIST). No new owner, type tag or Error variant is added. The exact contract
and closure are in [ordinary directory operations](docs/impl/43-ordinary-directory-plan.md).

### std.os memory observation

`os.physical_memory() -> Result<i64, Error>` and
`os.available_memory() -> Result<i64, Error>` are Impure nullary observations
requiring `import std.os`. Success reports bytes: total is positive; available
is nonnegative and bounded by the total queried in that operation. Values are
ordinary Copy results; no memory owner, borrowed view or allocation is returned.

Linux/WSL2 reads bounded `/proc/meminfo`: MemTotal supplies kernel-usable RAM
and MemAvailable supplies its estimate. These are the current kernel/VM view,
without cgroup or address-space-limit adjustment. macOS uses hw.memsize for total
and the explicit `(free_count + inactive_count) * host_page_size` advisory estimate
for available bytes. Speculative pages are already included in free_count.
No fallback, subprocess, environment setting or observation cache exists.
Unsupported, malformed or unrepresentable observations return Invalid; native
POSIX errors use the existing mapping. Native scratch is fixed; successful
results allocate no Align/Rust heap storage.

These observations neither reserve memory nor guarantee a later allocation.
They do not report VRAM or per-model usage. Calls are independent and do not
certify an atomic snapshot. Applications retain allocation checks and explicit
caps; container limits can be lower than the observed total. The exact native
query/cleanup order, bounds, ABI and owners are in
[OS memory observation](docs/impl/101-os-memory-observation-plan.md).

### std.os host observation

`os.host() -> Result<os.host_info, Error>` requires `import std.os` and is Impure.
The qualified-only ordinary Move record has declaration-order fields
`system: string`, `release: string`, `machine: string`, `cpu: Option<string>`,
and `logical_cpu_count: Option<i64>`. User construction, partial moves and recursive
Drop use ordinary record rules. Each successful call owns its strings independently,
including inside an arena; no observation buffer is retained.

On supported 64-bit Linux/macOS targets, system/release/machine are exact uname
sysname/release/machine strings. Validate them in that order, requiring a nonempty,
NUL-terminated native field and strict UTF-8, before querying the optional count
or allocating text. Missing terminators, empty text and invalid UTF-8 return
`Error.Invalid`; uname failures use the existing errno mapping. Native padding
past the first NUL is ignored. `cpu` is always None in this capability. A positive,
i64-representable `sysconf(_SC_NPROCESSORS_ONLN)` result becomes Some(count);
unavailable, nonpositive or unrepresentable counts become None without discarding
successful mandatory fields. Unsupported targets return `Error.Invalid`.

There are no arguments, defaults, environment reads, subprocesses, distribution-file
parsing, CPU-model inference, caches or global-state changes. OOM retains the normal
hard-error policy. The observation is not an authenticated identity or an atomic
snapshot, and its online CPU count makes no physical-machine, affinity or quota
promise. The exact contract and closure owners are in
[host observation](docs/impl/42-host-observation-plan.md).

### std.shm

[Named shared memory](docs/impl/std-design/shm.md) gives cooperating
processes a fixed-size region. The language exposes one Move attachment
with explicit copies and scoped in-place access. Drop detaches. Only explicit unlink removes its name.

```text
shm.create(name: str, size: i64) -> Result<shm.region, Error>
shm.open(name: str) -> Result<shm.region, Error>
r.len() -> i64
r.generation() -> Result<i64, Error>
r.read_into(offset: i64, out destination: slice<u8>) -> Result<i64, Error>
r.write(offset: i64, expected: i64, data: bytes) -> Result<i64, Error>
r.inspect(offset: i64, count: i64, action: fn(slice<u8>, i64) -> i64) -> Result<i64, Error>
r.edit(offset: i64, count: i64, expected: i64, action: fn(borrow mut slice<u8>) -> ()) -> Result<i64, Error>
r.unlink() -> Result<(), Error>
```

A successful read returns the generation of its complete snapshot. Write
publishes one window only if the expected generation is current and advances
it by one. Busy or stale operations fail without a partial transfer.
Inspect calls its action with the read-only window and generation, returning
the scalar it computes. Edit checks the expected generation, passes the
window by mutable borrow and publishes the next generation on normal return.
The [scoped operations](docs/impl/283-shared-memory-windows.md) hold the
region lock throughout and copy no payload. No view may outlive the action.
Write, edit and unlink require exclusive access to a bound handle. Only len is Pure.

### std.process

**R65 process capabilities.** The exact public contract
and implementation boundaries are [plan 50](docs/impl/50-r65-process-capability-handoff.md)
and its [common ledger](docs/impl/49-native-process-contract.md).
`wait` returns `Result<process.wait_result, Error>` and both capture results replace
`code()` with `status() -> process.wait_result`, without aliases. Termination is
`Exited(i64)` or `Signaled(i64)` and maximum RSS is `Option<i64>` bytes. Nonblocking
WNOWAIT status retains process-group authority until explicit reap; caller-buffer
reads use the existing writable `out`/no-alias model. Live capture, file output,
readiness, group control, process-table observations and explicit signal
subscriptions are native Linux/macOS capabilities.

The additional Linux-only facilities are explicit memory-file construction and
sealing in `std.fs`, admitted executable and namespace authority, controlled
inheritance, running-main-image observation and one exclusive `process.child_scope`.
The scope owns subreaping and certifies absence only through kernel wait ownership;
application code owns monitoring, limits and cleanup policy. No installed helper,
privileged service, dedicated user or VM is required. The exact ledgers are part
of this contract. Common child operations are implemented first; signal subscriptions
and Linux-only authority follow the capability order in plan 50.

```text
process.spawn(cmd: str, args: array<str>) -> Result<child, Error>  // fork+exec; the child owns its pid
ch.wait() -> Result<process.wait_result, Error> // reap once, cache typed status and optional RSS
ch.kill(sig: i64) -> Result<(), Error>
process.exec(cmd: str, args: array<str>) -> Result<(), Error>      // replace this image (returns only on error)
process.exit(code: i64)                  // run cleanup (flush buffered output), then exit
process.abort()                          // immediate `_exit(1)`, NO cleanup
process.cpu_count() -> i64               // parallelism available to THIS process (affinity/quota aware, >= 1)
```

`child` is a **Move** handle owning a direct child. Explicit `wait()` returns a typed
termination and optional maximum RSS, cached for repeated calls. Drop closes capture
reads and blocks in `wait4` until the child is reaped. `exit` and `abort` are the deliberate pair: `exit` runs ordinary cleanup so a buffered
`print` is flushed, `abort` is the no-cleanup escape.

`cpu_count` is the number a `task_group` worker count is sized against — the runtime schedules a
group's tasks on a pool sized from exactly this source, so a set of never-returning tasks larger
than it would leave the extra ones unstarted.

**Captured output.** `spawn` inherits the terminal, so reading a child's output goes through the
`command` builder instead:

```text
c := process.command(cmd: str, args: array<str>) -> command   // Move handle
c.cwd(dir: str)                    // set the child's working directory  -> ()
c.env(name: str, value: str)       // add/override one variable          -> ()
c.env_clear()                      // start the child environment empty  -> ()
c.timeout_ns(ns: i64)              // kill + Err(Timeout) past ns; 0 = no timeout  -> ()
c.max_capture_bytes(limit: i64)    // per-stream stdout/stderr bound; explicit 0 = empty only  -> ()
out := c.run() -> Result<run_output, Error>   // fork + capture; borrows c, so it is re-runnable
raw := c.run_bytes() -> Result<run_bytes, Error> // same capture as bytes; borrows c

out.status() -> process.wait_result
out.stdout() -> str    // captured stdout, a zero-copy view region-tied to `out`
out.stderr() -> str    // ditto
raw.status() -> process.wait_result
raw.stdout() -> slice<u8> // arbitrary bytes, zero-copy and region-tied to `raw`
raw.stderr() -> slice<u8>
```

The config methods are in-place setters on a bound local and yield `()`. A negative `timeout_ns`
or capture limit is a programmer error and aborts at the call. An unset capture limit preserves the
existing unbounded behavior; a selected non-negative limit applies independently to stdout and
stderr, exact-limit output succeeds, and the first byte beyond either limit signals the owned process
group when present, kills and reaps the direct child, discards both partial streams, and returns
`Error.Invalid`. A selected `0` therefore accepts
only two empty streams. `run` is where `Error.Timeout` (§4 "Result") is produced: the drain checks
the deadline before each poll/read checkpoint and through direct-child wait after pipe EOF, so an
already-observable timeout wins over cap overflow; either error is returned without a half-answer.
Hard pipe/wait failures signal the owned group when present, kill and reap the direct child, and
return their fixed `Error.Code` without partial output. `run_output` and `run_bytes` are Move
handles, not by-value structs, because each owns both captured buffers. The text handle validates
UTF-8 and returns `Error.Invalid` for invalid bytes; the byte handle preserves arbitrary bytes and
embedded NUL. All four output views are region-bound to their handle.

```align
c := process.command("git", ["git", "status", "--porcelain"])
c.cwd(repo_dir)
c.timeout_ns(30_000_000_000)          // 30 s
out := c.run()?
```

### std.env

```text
env.get(name: str) -> Result<Option<string>, Error>
env.set(name: str, value: str) -> Result<(), Error>
```

`env.get` returns `Ok(None)` only when the name is unset. A present empty value
is `Ok(Some(""))`; other present values are copied into an independently owned
string. Names must be nonempty UTF-8 without NUL or `=`. Invalid names and
native values that are not valid UTF-8 return `Error.Invalid`; no lossy decoding
or absence coercion occurs. Name validation precedes environment lookup and
output allocation; value validation precedes output allocation. The name is
borrowed only for the call, with transient NUL-terminated native scratch.
Successful nonempty output owns one payload; absent, invalid and empty output
allocate no payload. A later sequential `env.set` does not change that copy.
Environment mutation must not overlap environment access; the existing native
concurrency restriction remains, with no hidden serialization.

`args` is deliberately **not** here: `main(args: array<str>)` (§17/§19) is the one way to reach
argv — there is no `env.args`.

### std.time

```text
time.now()      -> i64   // wall clock, UNIX epoch nanoseconds
time.instant()  -> i64   // monotonic nanoseconds
time.sleep(ns: i64)
```

One duration representation, an `i64` nanosecond count — there is no `Duration` type ("one way").

The named wire-format extension uses UTC and the proleptic Gregorian calendar, with no locale,
timezone database or leap-second timeline. The five formatters `rfc3339`, `rfc3339_ms`, `rfc1123`,
`basic_iso`, `basic_date` take `ns: i64` and return `Result<string, Error>`; matching
`parse_NAME(input: str)` functions return `Result<i64, Error>`. Formatters floor toward negative
infinity at nanosecond, millisecond, second, second and day resolution respectively. An
unrepresentable floored instant is `Error.Invalid` before allocation. Success returns an owned
string whose matching parser recovers that instant. RFC3339 preserves a minimal nonzero fraction;
RFC3339-ms prints exactly three fractional digits, RFC1123 prints English IMF-fixdate, and basic
ISO/date print `YYYYMMDDTHHMMSSZ`/`YYYYMMDD`.

Parsers borrow text only during the call, allocate nothing and reject malformed or out-of-range
values as `Error.Invalid`. They consume the entire formatter grammar, with RFC3339-only
compatibility for lowercase t/z and known numeric offsets. RFC3339 accepts absent or 1–9 fractional
digits; RFC3339-ms requires exactly three. Unknown `-00:00`, leap seconds, invalid dates/weekdays,
NUL, non-ASCII, whitespace and obsolete HTTP dates are rejected. All ten are pure transforms.
The exact bounded grammar, endpoint, ABI and ownership contract is in `docs/impl/std-design/time.md`.


### std.net

`unix.listen(path: str) -> Result<unix_listener, Error>` and
`unix.connect(path: str) -> Result<unix_conn, Error>` open blocking filesystem
Unix streams. A bound listener's `accept() -> Result<unix_conn, Error>`
returns an independent connection. Both types are Move handles. Bound
connections lend `reader()` and `writer()` just like TCP. Empty paths,
embedded NUL and paths longer than 103 bytes on macOS or 107 on Linux
return `Error.Invalid`. No operation, including Drop, unlinks a path.

A bound TCP connection, listener or UDP socket provides `local_addr() -> Result<net.endpoint, Error>`.
`net.endpoint { host: string, port: i64 }` owns its numeric host, including any IPv6 scope.
Port zero requests a kernel-assigned port from `tcp.listen` or `udp.bind`.
`u.recv_from(buf: mut buffer) -> Result<net.datagram, Error>` returns
`net.datagram { n: i64, peer: net.endpoint }`. The count is the number of bytes that fit.
A zero-capacity destination fails before receiving. An empty datagram carries its sender.

```text
tcp
unix
udp
dns
socket
```

### std.cli

A parser over `main(args: array<str>)`'s `array<str>` (§17) — the one way to reach argv (`std.env`
above: "there is no `env.args`"); `std.cli` is not a second argv source.
The same parser also accepts a borrowed `slice<str>`, such as `args[1..]` for
a subcommand. Both carriers are borrowed only for the synchronous call; parsed
names and values are independently owned. No argv array is materialized for a
slice. Fixed arrays use an explicit `[..]` slice.

```text
c := cli.command(name: str)                    // builder
c.flag_bool(name: str)                          // register a bool flag (default false)
c.flag_str(name: str, default: str)             // register a str flag with a default
c.flag_i64(name: str, default: i64)             // register an i64 flag with a default
c.flag_f64(name: str, default: f64)             // register an f64 flag with a default
c.parse(args: array<str>) -> Result<parsed, Error> // also accepts slice<str>
p.get_bool(name: str) -> bool                   // total after a successful parse (see below)
p.get_str(name: str) -> str
p.get_i64(name: str) -> i64
p.get_f64(name: str) -> f64
p.occurrences(name: str) -> i64                 // explicit uses; zero for an omitted flag
c.usage() -> string
```

**Lookups are total, not fallible — validation happens once, at `parse`.** Every registered flag
has a value after `c.parse(args)?` succeeds: the one given on the command line, or the default from
its `flag_*` registration (`bool` defaults to `false`). So `p.get_bool`/`get_str`/`get_i64`/`get_f64` never
fail and return the value directly — the same shape as `json.decode`, where decoding validates the
whole input and field access is then a plain read. But the lookup itself is only **checked at
runtime**: `p.get_bool(name)`/`get_str`/`get_i64`/`get_f64` return the parsed value or default for a
registered flag, and a `get_*` call for a name that was never registered, or against the wrong
flag's type, **aborts at runtime** — the same "programmer error aborts, never silently misbehaves"
rule as out-of-bounds indexing or div-by-zero. Align has no comptime evaluator, so there is no
compile-time way to check a `get_*` call against the flag set the builder happened to register at
runtime — a static check here would need flow-dependent typing (the value registered by a prior
`flag_*` call determining what a later `get_*` call may accept), which is a second, ad hoc type
mechanism and so contradicts One way. All *input* errors (unknown flag, missing value, wrong kind,
bad `i64` literal) are surfaced by `parse` as `Error.Invalid` — the same fixed mapping as every
other `std` fn — with `c.usage()` available to render help. Once a derive/declarative flag-spec
mechanism exists (see below), `get_*` calls against it can move to compile-time validation; this
runtime-checked lookup is the v1 shape for the explicit builder.

**`parse` borrows the command, it does not consume it.** `c.parse(args)` reads the registered-flag
table by borrow, so `c.usage()` stays callable *after* `parse` — including on the `Err` path, which
is exactly when help is wanted. (If `parse` moved `c`, a parse failure would leave you unable to
render usage.)

**v1 argv grammar.** `parse` treats `args[0]` as the program name (the `main(args)` convention) and
reads flags from `args[1..]` in three forms: `--name` (a bool flag, set to `true`), `--name value`
(the value is the next token), and `--name=value` (str/i64/f64 flags). A bool flag takes no value; a
str/i64/f64 flag with no following value, an unknown flag, a bare positional token, or a malformed `i64`/`f64`
is an *input* error (`Error.Invalid`). Richer conventions (`-x` short flags, `--` end-of-flags,
clustered bools, positionals) are deferred behind this same signature.
The selected span supplies its own element zero: for `args[1..]`, the subcommand
name is skipped. Empty and one-element spans parse only defaults. Slice bounds
are checked before parsing; no arguments outside the selected span are read.
Length-delimited string values preserve embedded NUL. Parsed output can outlive
the command, argv headers and their text backing; `get_str` still borrows parsed.
[Plan206](docs/impl/206-cli-argument-slices.md) owns carrier validation and tests.

**v1 is an explicit flag-registration builder API.** Align has no derive/attributes yet, so
decoding straight into a struct (the `json.decode`-shaped ideal) waits for that mechanism. This API
shape is a v1 provisional: builder vs. a declarative spec is revisited once derive lands.

**Finite floats and occurrences.** `flag_f64` takes an exact `f64` default.
Before reading argv or allocating parsed entries, `parse` rejects any registered
nonfinite default with `Error.Invalid`, including a duplicate registration or an
overridden default. Float argv values must be complete ASCII JSON numbers:
`-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`. Whitespace, leading plus/zeros,
hex, NaN, infinity, embedded NUL and trailing bytes reject. Conversion rounds to
binary64 with nearest/ties-to-even independently of host rounding mode; overflow
rejects, while subnormals, underflow to signed zero and negative zero are valid.
Application-specific ranges remain explicit caller checks.

`occurrences` accepts every registered flag kind. It counts explicit options,
including repeated bools and empty string values, across both value spellings;
defaults count zero. Separate value tokens are consumed verbatim, even if they
look like flags. Values still use the last occurrence; repeated registrations
still select the first registered kind/default for that name. Each parse starts
new counts. Checked count overflow returns `Error.Invalid`. Unknown names abort
like an unknown getter; `get_f64` also aborts on the wrong kind. Both operations
borrow their bound parsed local and name only during the call, allocate nothing,
and return independent Copy scalars. They do not extend string-view lifetimes.
Parsing still owns its copied strings, releases partial entries on failure and
keeps the command reusable. Usage adds registration-order f64 defaults, including
nonfinite defaults before parse rejects them, using existing display rendering.

The exact compiler/runtime closure and tests are in
[plan181](docs/impl/181-cli-float-occurrences.md).

### std.log

`std.log` is the implemented explicit level-gated line sink. Each logger owns its writer and
minimum level; it introduces no global process policy:

```text
log.level { Debug, Info, Warn, Error, Off }
log.new(output: writer, minimum: log.level) -> log.logger
l.enabled(level: log.level) -> bool
l.line(level: log.level, message: str|string|builder) -> ()
l.flush() -> Result<(), Error>
```

`log.level` is a Copy tag-only sum with exact severity order
`Debug < Info < Warn < Error < Off`. A record is enabled when its level is not `Off` and is at
least the logger's minimum; minimum `Off` disables all records. `log.new` consumes one existing
`writer`, performs no I/O, and returns a nominal Move `log.logger` that solely owns that writer.
It preserves the writer's descriptor provenance and exact region: an owning writer still closes its
fd, a standard-stream writer still borrows its static process fd, and a connection-derived logger
remains tied to its `tcp_conn`. Wrapping a writer never turns a borrowed fd into an owned or static
fd.
The logger follows the ordinary single-owner handle rules: it must be bound before a method call,
may move through parameters, returns, fields, and scalar tagged payloads, and is rejected from
collections, tuples, boxes, parallel transport, captures, globals, and native signatures. Logger
Drop delegates once to the writer's best-effort flush/close-if-owned cleanup.

`line` evaluates receiver, level, and message eagerly and exactly once, then gates internally.
Use `if l.enabled(level) { ... }` when construction of a disabled template or builder must also be
skipped. An enabled record is exactly one of `[DEBUG] `, `[INFO] `, `[WARN] `, or `[ERROR] `;
the message with backslash, LF, and CR bytes rendered respectively as `\\`, `\n`, and `\r`; then
one LF byte. Other valid UTF-8 bytes, including NUL and tab, are unchanged. The transform scans in
O(message bytes), uses O(1) extra memory, and allocates no owned value; caller-created templates,
strings, and builders retain their visible allocation behavior. There is no record-atomicity,
delivery, durability, cross-logger ordering, or terminal-safety promise.

Writing is best effort: the first nonzero writer status stops the current record and is retained;
`line` returns Unit, emits no fallback, and every later line is suppressed. `flush` returns that
first status through the one fixed std `Error` mapping without another sink operation, or flushes
the underlying writer once and retains/returns a new failure. Successful flush leaves the logger
enabled. Drop errors remain unobservable, so a caller that needs delivery evidence uses an explicit
`flush()?` checkpoint.

There is no timestamp, source location, target, process/thread id, structured-field or JSON mode,
multiline mode, rotation, file constructor, dynamic minimum setter, asynchronous queue, fatal level,
or global/default logger. Formatting stays the existing `template`/`builder` mechanism and its
shipped `write`/`write_int`/`write_bool`/`write_char`/`write_float` methods; `std.log` does not add
variadic formatting or a `write_hex` method. The exact public, ABI, allocation, validation, and
implementation closure ledger is `docs/impl/std-design/log.md`.

### std.encoding

```text
encoding.base64_encode(data: bytes) -> string          // owned; standard alphabet + padding
encoding.base64_decode(s: str) -> Result<buffer, Error> // invalid input -> Error.Invalid
encoding.base64url_encode(data: bytes) -> string        // URL-safe alphabet, no padding
encoding.base64url_decode(s: str) -> Result<buffer, Error>
encoding.hex_encode(data: bytes) -> string
encoding.hex_decode(s: str) -> Result<buffer, Error>
encoding.percent_encode(data: bytes) -> string          // RFC 3986 URI component; %XX, upper-case
encoding.percent_encode_path(data: bytes) -> string     // same rule, preserving `/`
encoding.percent_decode(s: str) -> Result<buffer, Error> // `%` not followed by 2 hex -> Error.Invalid
encoding.form_encode(data: bytes) -> string             // x-www-form-urlencoded; space -> `+`
encoding.form_decode(s: str) -> Result<buffer, Error>    // `+` -> space, %XX -> byte
encoding.html_escape(data: str) -> string               // & < > " ' -> entities (text + attribute safe)
encoding.utf8_valid(b: bytes) -> bool                   // check before turning bytes into str
```

`html_escape` accepts text (`str` or an owned `string` borrowed for the call), not
raw bytes. Convert a byte view explicitly with `.as_str()?` before escaping it.
It preserves all other UTF-8 bytes, including embedded NUL, and returns independent
owned output; empty output allocates nothing. Invalid native text or detectable
malformed extent aborts before allocation. The exact admission contract is in
`docs/impl/122-html-text-admission.md`.

Decode returns an owned `buffer` — `bytes` carries no UTF-8 invariant, so a decoded blob is not a
`str` — consistent with the sink/owned-return convention above. SIMD (Lemire's
Base64-at-memcpy-speed) is an internal optimization; it does not change these signatures. Encode
returns `string`; a builder-sink variant is a later addition once bulk-output demand appears.

`percent_encode_path` preserves unreserved bytes and `/`, without decoding existing
escapes or normalizing dot segments/slash runs. It accepts bytes, str or call-borrowed string and
returns independently owned output. It is encode-only; the common percent decoder recovers bytes.
Exact cloud-prerequisite contract: `docs/impl/std-design/time.md`.

### std.regex

Regular expressions are a standard-library facility, not language syntax. Patterns are ordinary
`str` values compiled explicitly into an owned Move handle:

```text
regex.compile(pattern: str) -> Result<regex, Error>
re.is_match(text: str) -> bool
re.find(text: str) -> Option<regex_match>
re.find_at(text: str, start: i64) -> Option<regex_match>

regex_match { start: i64, end: i64 }
```

`regex` owns a compiled automaton and is `Drop`-freed; search methods borrow it, so callers compile
once and reuse it explicitly. `regex_match` is a builtin Copy struct. Its half-open `start..end`
positions are UTF-8 **byte offsets** and always character boundaries. `find_at` takes the same kind
of byte offset; a negative, past-end, or non-character-boundary start is a programmer error and
aborts like an invalid slice boundary. Invalid pattern syntax, a pattern over 64 KiB, or a compiled
program over the 10 MiB engine limit yields `Error.Invalid`.

The v1 engine is the Rust `regex` crate: automata-based, worst-case linear in searched input for a
fixed compiled pattern, with Unicode enabled by default. Look-around and backreferences are not
supported; this is intentional to retain predictable search complexity. There is no implicit
global cache, no `rx"..."` literal, and no compiler-time regex execution. Captures, replacement,
iteration, and split remain additive library slices after a concrete application consumer appears.

### std.xml

`std.xml` is a secure, forward-only reader for one in-memory UTF-8 XML 1.0 document:

```text
xml.event { Start, End, Text }
xml.reader
xml.parse(input: string) -> Result<xml.reader, Error>
r.next() -> Option<xml.event>
r.name() -> str
r.attribute_count() -> i64
r.attribute_name(index: i64) -> str
r.attribute_value(index: i64) -> string
r.text() -> string
```

`parse` consumes the owned string so a successful Move reader retains its allocation without a
hidden copy. It validates the complete document before publication; malformed or unsupported input
is `Error.Invalid`, and `next` is therefore total until `None`. Element/attribute names are
zero-copy lexical views tied to the current cursor state. Normalized attribute values and text are
fresh owned strings because entity/reference decoding can make them non-contiguous. An empty tag
emits `Start` then `End`; comments and the optional XML declaration emit no event.

The accepted profile is XML 1.0 Fifth Edition over UTF-8, with exact version `1.0`, an absent or
case-insensitive `UTF-8` encoding declaration, one root, depth at most 256, and at most 256
attributes per element. It accepts comments, CDATA, the five predefined entities, numeric character
references, and complete Unicode XML names. It rejects every DOCTYPE and DTD markup declaration, custom or
external entity, and processing instruction before reader publication, closing XXE and exponential
entity expansion by construction. Namespaces are not expanded or binding-validated: colons and
`xmlns` remain lexical XML names/attributes. There is no DOM, schema validation, query API,
serializer, file/network loader, implicit encoding, or ambient configuration. The exact grammar,
event, allocation, ABI, and closure ledger is `docs/impl/std-design/xml.md`.

### std.compress

```text
compress.gzip_compress(data: bytes, level: i64) -> Result<buffer, Error>
compress.gzip_decompress(data: bytes, max_bytes: i64 = 1073741824) -> Result<buffer, Error>
compress.zstd_compress(data: bytes, level: i64) -> Result<buffer, Error>
compress.zstd_decompress(data: bytes, max_bytes: i64 = 1073741824) -> Result<buffer, Error>
compress.zlib_compress(data: bytes, level: i64) -> Result<buffer, Error>
compress.zlib_decompress(data: bytes, max_bytes: i64 = 1073741824) -> Result<buffer, Error>
compress.deflate_raw_compress(data: bytes, level: i64) -> Result<buffer, Error>
compress.deflate_raw_decompress(data: bytes, max_bytes: i64 = 1073741824) -> Result<buffer, Error>
compress.zlib_compress(data: bytes, level: i64, dictionary: bytes) -> Result<buffer, Error>
compress.zlib_decompress(data: bytes, max_bytes: i64, dictionary: bytes) -> Result<buffer, Error>
compress.deflate_raw_compress(data: bytes, level: i64, dictionary: bytes) -> Result<buffer, Error>
compress.deflate_raw_decompress(data: bytes, max_bytes: i64, dictionary: bytes) -> Result<buffer, Error>
compress.zstd_compress(data: bytes, level: i64, dictionary: bytes) -> Result<buffer, Error>
compress.zstd_decompress(data: bytes, max_bytes: i64, dictionary: bytes) -> Result<buffer, Error>
compress.crc32(data: bytes, previous: u32 = 0) -> u32
```

`compress.crc32` is the CRC-32 of gzip, PNG and ZIP: reflected polynomial `0xedb88320`, all
bits inverted before and after. It borrows `data` and is Pure: no allocation, no
error. `previous` is the checksum of the bytes before `data`, so a checksum can be taken in
parts: `crc32(b, crc32(a))` is that of `a` with `b` behind it. The checksum of no bytes is 0, and
of no further bytes `previous`. It finds damage by accident, not by intent; for that take `std.crypto`.

Zlib, raw DEFLATE and Zstandard accept a third positional `dictionary: bytes`
after the explicit level or output limit. The call borrows both views through
all three operand evaluations and the native operation. An empty dictionary
selects ordinary framing. Zlib checks the requested Adler-32 identifier. Raw
DEFLATE carries no identifier or checksum, so a wrong dictionary can decode
to different bytes. Zstandard accepts raw or trained dictionaries, treats
fewer than eight bytes as empty, and uses one dictionary across all frames.
Malformed trained headers and mismatched frame dictionary IDs return
`Error.Invalid`. Gzip accepts its original arities.

All four decoders accept an optional second `max_bytes`, default 1073741824.
It must be i64 in `0..=1073741824`; an invalid value aborts after source-order operand
evaluation, before input inspection or native initialization. Zero admits complete
empty-output streams only; excess output returns `Error.Invalid`. Output allocation
requests and payload-buffer writes stay within the limit, with a separate one-byte
stack overflow probe. Allocator rounding, realloc overlap, native workspace, the
buffer header and RSS are not bounded by this argument. No full-limit upfront
allocation is required. Input remains live through limit evaluation.

Inputs of the codecs are borrowed binary views; successful output is an independent owned buffer. Their calls are
Impure. Gzip and zstd decompression consumes one or more complete gzip members or current ordinary/skippable
zstd frames and concatenates their outputs; skippable frames contribute no bytes. Empty input,
legacy zstd, corrupt/truncated later frames, and trailing bytes (including gzip zero padding)
return `Error.Invalid`, with no partial output. The inclusive caller limit (default 1 GiB) applies to aggregate
output; gzip/zstd exact-limit empty/skippable suffixes remain valid. Native resource/output allocation
failures retain `Error.Code`; final header OOM retains terminal runtime policy. The limit does not
bound native workspace or RSS. See `docs/impl/std-design/compress.md` for exact format admission,
error precedence, and allocation rules.

Zlib and raw DEFLATE use `libz` with window bits 15 and -15 respectively.
Each decompressor requires exactly one complete stream and all input consumed;
a second stream or any trailing byte is `Error.Invalid`. Raw final-byte padding
bits remain part of that byte; raw DEFLATE has no checksum or identifying magic.
Zlib rejects bad checksums and unsatisfied dictionary requests. Both keep the inclusive caller
output cap, atomic owned output, Impure effect and existing error mapping.
Compression emits one stream, even for empty input. Levels are `i64` 0..=9;
out-of-range levels abort before native initialization, as for gzip. The source
arguments evaluate in order. [Plan226](docs/impl/226-deflate-framing.md) owns this completion.

**Reader-to-writer compression.**

```text
compress.gzip_compress_to(source: reader, destination: writer, level: i64) -> Result<i64, Error>
compress.gzip_decompress_to(source: reader, destination: writer, max_bytes: i64 = 1073741824) -> Result<i64, Error>
compress.zlib_compress_to(source: reader, destination: writer, level: i64) -> Result<i64, Error>
compress.zlib_decompress_to(source: reader, destination: writer, max_bytes: i64 = 1073741824) -> Result<i64, Error>
compress.deflate_raw_compress_to(source: reader, destination: writer, level: i64) -> Result<i64, Error>
compress.deflate_raw_decompress_to(source: reader, destination: writer, max_bytes: i64 = 1073741824) -> Result<i64, Error>
compress.zstd_compress_to(source: reader, destination: writer, level: i64) -> Result<i64, Error>
compress.zstd_decompress_to(source: reader, destination: writer, max_bytes: i64 = 1073741824) -> Result<i64, Error>
```

Zlib, raw DEFLATE and Zstandard additionally accept a final dictionary after an explicit level
or limit. The dictionary has the same framing and validation rules as in the one-shot calls.
Each Impure call borrows its reader, writer and dictionary in source order. File and buffered
handles must be bound to locals. The unbuffered standard handles can be passed directly.

Success returns the number of output bytes accepted by the writer. The caller controls flushing.
Encoding emits one complete stream, including for empty input. Decoding checks through EOF,
including checksums and every trailing member under the format's ordinary admission rules.
Any nonnegative i64 output limit is accepted, inclusive. Negative limits and invalid levels abort.
An error can follow committed output, and the reader may have advanced by a window. Each payload
window is at most 64 KiB; native workspace and caller-owned buffers are separate.

### std.rand

Non-cryptographic use (`std.crypto` is the cryptographic counterpart).

```text
rand.seed() -> rng             // OS getrandom-seeded
rand.seed_with(s: i64) -> rng  // deterministic (tests / reproducibility)
r.next() -> i64                    // rng is a mut receiver; state advances each call — Xoshiro256++ class
r.range(lo: i64, hi: i64) -> i64   // uniform [lo, hi), bias-free (Lemire nearly-divisionless)
r.shuffle(out xs: slice<T>)        // Fisher-Yates
r.sample(xs: slice<T>, k: i64) -> array<T>   // k items, without replacement
```

`rng` is a **Copy** value — a small state-only struct, no fd/ownership — deliberately unlike the
Move `reader`/`writer` handles: it holds no external resource, so Copy is the right default, not a
special case. Ordinary record fields, including nested and generic fields, may
hold `rng`; copying or replacing a field copies its exact four-word state without
allocation or reseeding. Other fields retain their existing ownership and
lifetime rules. RNG state has internal size 32 bytes and natural alignment 8;
this grants no C layout or raw-state export. Methods require a bound mutable
local receiver. To advance a stored field, pass its mutable place to an ordinary
function with a `borrow mut value: rng` parameter; that function calls
`value.next()` (or the other methods). `state.random.next()` itself is not an
admitted receiver. Shared/immutable or overlapping mutable borrows reject.
Containing records use existing supported record positions; direct RNG scalar
arrays/slices/tagged payloads, SoA, JSON, RegionPlain and heap record builders
remain excluded. Methods take a `mut` receiver to advance the state. The OS seed comes from
`getrandom`/`urandom` — never raw `RDRAND`/`RNDR` (outside the x86-64-v2/armv8-a baseline, `SIGILL`
on older silicon; `docs/open-questions.md` #342). `rand.seed`'s OS call is assumed not to fail in
practice; a real failure **aborts** (it is not surfaced as a `Result` — seeding is not a fallible
user-facing operation), like the other runtime traps.
`lo >= hi` on `r.range` is a programmer error and aborts at runtime (like out-of-bounds indexing /
div-by-zero) — there is no non-empty range to draw from. Likewise `r.sample`'s `k < 0` or
`k > xs.len()` aborts at runtime: sampling more distinct items than exist, without replacement, is
impossible.

### std.crypto

Cryptographic use. EVP-backed operations use OpenSSL libcrypto, which the compiler links only when
a used capability requires it. Most operations work with OpenSSL ≥ 3.0; `argon2id` requires the
`ARGON2ID` provider added in OpenSSL 3.2 and returns `Error.Code` when that provider is unavailable.
See `docs/impl/std-design/crypto.md` for the full design. `constant_time_equal` is the one
self-hosted primitive and its branchless (constant-time) property is verified against the compiled
machine code, not just the source.

```text
crypto.random(out: mut buffer)                                  // OS CSPRNG fill
crypto.sha256(data: bytes) -> array<u8>                         // 32-byte digest
crypto.sha512(data: bytes) -> array<u8>                         // 64-byte digest
crypto.blake3(data: bytes) -> array<u8>                         // 32 owned bytes, unkeyed BLAKE3
crypto.hmac_sha256(key: bytes, data: bytes) -> array<u8>        // 32-byte tag
crypto.hkdf_sha256(salt: bytes, ikm: bytes, info: bytes, len: i64) -> Result<buffer, Error>
crypto.argon2id(password: bytes, salt: bytes, params: argon2_params) -> Result<buffer, Error>
crypto.aes_gcm_seal(key: bytes, nonce: bytes, plaintext: bytes, aad: bytes) -> Result<buffer, Error>
crypto.aes_gcm_open(key: bytes, nonce: bytes, ciphertext: bytes, aad: bytes) -> Result<buffer, Error>
crypto.chacha20_poly1305_seal(...) / _open(...)                 // same shape as aes_gcm
crypto.constant_time_equal(a: bytes, b: bytes) -> bool          // CT — self-hosted
```


Incremental SHA-256 uses `crypto.sha256_stream() -> crypto.digest`,
`d.update(data: bytes) -> ()`, and consuming `d.finish() -> array<u8>`.
The qualified-only `crypto.digest` requires `import std.crypto` and is a Move
owner of one fixed EVP context. Update accepts str, string auto-borrow, or
slice<u8>; buffer and array inputs require explicit `.bytes()` or slicing.
Inputs are not retained and may contain NUL or be empty. Update requires a bound
owned local or exclusive borrowed parameter; Finish requires a bound owned local
or by-value parameter and returns exactly 32 independently owned bytes.
All three operations are Impure. Provider/allocation failure and cumulative
length exceeding `2^61-1` abort, matching the one-shot digest failure model.
No clone/reset/algorithm selector is provided. Ordinary owning carriers use the
existing Move/Drop rules; direct digest collections, tuple/box storage, native
exposure and parallel capture are excluded. The complete carrier and native
contract is [plan 41](docs/impl/41-incremental-sha256-plan.md).

The asymmetric signature extension adds six algorithm-and-class-specific Move key types and the
following exact surface. It shipped on 2026-08-30.

```text
crypto.rs256_private_key_from_pem(pem: str) -> Result<rs256_private_key, Error>
crypto.es256_private_key_from_pem(pem: str) -> Result<es256_private_key, Error>
crypto.ed25519_private_key_from_pem(pem: str) -> Result<ed25519_private_key, Error>
crypto.rs256_public_key_from_pem(pem: str) -> Result<rs256_public_key, Error>
crypto.es256_public_key_from_pem(pem: str) -> Result<es256_public_key, Error>
crypto.ed25519_public_key_from_pem(pem: str) -> Result<ed25519_public_key, Error>
crypto.rs256_public_key_from_jwk(n: bytes, e: bytes) -> Result<rs256_public_key, Error>
crypto.es256_public_key_from_jwk(x: bytes, y: bytes) -> Result<es256_public_key, Error>
crypto.ed25519_public_key_from_jwk(x: bytes) -> Result<ed25519_public_key, Error>
crypto.rs256_sign(borrow key: rs256_private_key, message: bytes) -> Result<buffer, Error>
crypto.es256_sign(borrow key: es256_private_key, message: bytes) -> Result<buffer, Error>
crypto.ed25519_sign(borrow key: ed25519_private_key, message: bytes) -> Result<buffer, Error>
crypto.rs256_verify(borrow key: rs256_public_key, message: bytes, signature: bytes) -> Result<bool, Error>
crypto.es256_verify(borrow key: es256_public_key, message: bytes, signature: bytes) -> Result<bool, Error>
crypto.ed25519_verify(borrow key: ed25519_public_key, message: bytes, signature: bytes) -> Result<bool, Error>
```

RS256 is RSASSA-PKCS1-v1_5 with SHA-256. ES256 is P-256 ECDSA with SHA-256 and uses the
JOSE 64-byte `r || s` signature rather than DER. Ed25519 is pure Ed25519 with no caller-selected
digest, context, or prehash. The PEM constructors accept one bounded unencrypted canonical PKCS#8
v1 `PrivateKeyInfo` with version zero under `PRIVATE KEY`, or canonical SPKI under `PUBLIC KEY`;
`OneAsymmetricKey` and encrypted/traditional/certificate/OpenSSH forms reject without a password or
ambient I/O. Private input uses only the PKCS#8-specific decoder/import path, and every wrapper-owned
decoded or re-encoded private DER buffer is cleansed before free. The JWK constructors take
already-base64url-decoded public fields and
perform complete algorithm/size/point validation. Each key is an independent Move owner of a shell
that pins a private OpenSSL context and its built-in default provider; every fetch uses exact
`provider=default`, and global provider configuration cannot substitute it. Ed25519 point admission
independently checks canonical RFC 8032 recovery and rejects small-order public points rather than
delegating that invariant to `EVP_PKEY_public_check`. Sign/verify borrow the key and complete message.
Constructor/key-format or malformed internal ABI input is `Error.Invalid`; each OpenSSL call clears
and drains its thread-local error queue, with only the closed input-rejection set mapping Invalid and
empty/unknown/resource/internal/fetch failures mapping `Error.Code(0)`. Every signature
length/encoding/mathematical mismatch after valid byte views is `Ok(false)`. Key construction is a
trusted setup operation with no timing promise. Signing an admitted key is constant-time with
respect to private-key/message contents at fixed public lengths under the pointer-verified built-in
OpenSSL default-provider dependency. The exact PEM grammar, RSA bounds, validation/error precedence,
private-secret cleanup, ownership/allocation rules, ABI,
cache identity, timing boundary, and closure matrix are authoritative in
`docs/impl/std-design/crypto.md`.

`argon2_params { m_cost: i64, t_cost: i64, parallelism: i64, len: i64 }` is a builtin struct
(reserved name, ordinary struct literal): memory cost in KiB, iterations, lanes, and output
length in bytes. AEAD uses 32-byte keys and 12-byte nonces; seal output is
`ciphertext || 16-byte tag` (one buffer), and `open` is all-or-nothing — any failure returns a
single opaque `Error.Invalid` with zero plaintext bytes released. Nonce reuse under the same key
is catastrophic; v1 does not auto-generate nonces (pair with `crypto.random`).

### std.http

A primitive, not a framework.

`http.tls_client(origin: str, trust_pem: bytes, certificate_chain_pem: bytes, private_key_pem: bytes, crls_pem: bytes, resume_sessions: bool = false) -> Result<http_client, Error>` creates a Move client bound to one verified HTTPS origin. With explicit roots and empty CRLs, the final flag enables single-use session resumption bounded by the original authentication and 90 seconds. Explicit CA roots replace system trust. An optional client certificate chain and key are supplied together. Nonempty CRLs require explicit roots and fresh verification on every request. Construction borrows all inputs and retains its parsed credentials. The exact PEM, origin, failure and pool rules are in `docs/impl/269-private-http-client-tls.md`.

An `http_server` owns an optional inbound request-body cap:
`srv.max_request_body_bytes(limit: i64) -> ()` sets it before a subsequent
`accept()`. Zero restores the 1 GiB default. A positive value up to 1 GiB bounds
the framed body before receive growth; invalid values abort before mutation.
An explicitly over-limit `Content-Length` closes that connection and returns
`Error.Invalid` from `accept()` while the listener remains usable. The caller
handles that refusal to continue accepting. Other malformed requests retain
the server's skip-and-wait behavior. The exact receive and ownership rules are
in `docs/impl/std-design/http.md`.

`cl.request_http2(req: http_request) -> Result<http_response, Error>` borrows a bound client,
consumes the request and returns a complete owned response. It requires fresh verified HTTPS
and ALPN `h2`, with the same origin, identity, CRL, timeout and body-limit policy.
The HTTP/1.1 pool and session slots stay independent.
`cl.request_stream_http2(req: http_request) -> Result<http2_streams, Error>` opens one
such connection and queues stream 1. The independent Move owner accepts up to 32 same-origin
requests, all with the same effective timeout. With offline CRLs, only stream 1 is allowed.
Before advancing, `s.submit(req: http_request) -> Result<i64, Error>` queues another request
and returns its stream ID. Both methods consume their request even on failure.
`s.next(out: mut buffer) -> Result<i64, Error>` returns the ID for each final head, body
piece and end event, then zero on complete success. Reuse a positive-capacity buffer.
`s.status() -> i64`, `s.header(name: str) -> Option<str>` and `s.ended() -> bool` observe
the current event. Header views borrow the owner across advances. Each response has its
own limit. An exchange failure ends the set. All these operations are impure.
[Multiplexed response streams](docs/impl/284-http2-streams.md) and
[HTTP/2 client contract](docs/impl/279-http2-client.md)

The HTTP/1.1 whole-body client has explicit receive limits at both reusable-client and request scope:

```text
cl.max_response_body_bytes(limit: i64) -> ()
r.max_response_body_bytes(limit: i64) -> ()
```

Zero clears the client limit or makes a request inherit its client. A positive request limit can
only narrow the positive client limit or the fixed 1 GiB default. Invalid values abort before state
changes. The cap is enforced while Content-Length, chunked, or close-delimited payload bytes are
received; exact fit succeeds, while the first recognizable excess returns the reserved
`Error.Code(-1)` with no partial response and a closed connection. Bodyless `HEAD`/`204`/`304`
responses validate their framing metadata but do not compare a valid declared magnitude with the
cap. A configured 262,144-byte cap bounds aggregate live Align-owned response storage to 557,056
bytes: body cap + 262,144-byte cumulative head allowance + one 32,768-byte read scratch. The full
framing, allocation, cleanup, batch, TLS, and error-precedence contract is the Request 5 ledger in
`docs/impl/std-design/http.md`.

The implemented post-`pkg.db` streaming receive surface keeps that whole-body terminal unchanged:

```text
cl.request_stream(req: request) -> Result<http_read_stream, Error>
stream.status() -> i64
stream.header(name: str) -> Option<str>
stream.read(out: mut buffer) -> Result<i64, Error>  // de-framed bytes; 0 = complete
events := stream.sse()                              // consumes stream
events.status() -> i64
events.header(name: str) -> Option<str>
events.last_event_id() -> str
events.retry_ms() -> Option<i64>
events.next(out: mut buffer) -> Result<Option<http_sse_event>, Error>

http_sse_event { event: str, data: str, last_event_id: str, retry_ms: Option<i64> }
```

Both streams are dependent Move resources: they own the checked-out connection and decoder state,
retain a shared borrow of the creating client, and return an exactly completed self-delimited
connection to that client's pool. Mid-body Drop closes without draining. Raw reads overwrite a
caller-owned fixed-capacity buffer and expose no HTTP chunk/trailer framing. A positive selected
`max_response_body_bytes` remains a cumulative decoded-byte cap; when both scopes are unset, a
stream has no cumulative total cap because it never materializes the whole body. The per-operation
timeout snapshot remains active on every later receive. Each body-facing call gets a fresh 262,144
byte chunk-framing work allowance, so indefinite chunked streams do not inherit the whole-message
framing counter while one call remains bounded. Its complete finite storage grammar is
`C ::= stream | Option<C> | Result<C,N> | Result<N,C> | Result<C,C>`, where `N` contains no stream.
Only builtin-tag edges carry the creating-client dependency. One cycle-safe exhaustive classifier
over every type discriminator rejects any other storage edge by default, including user
structs/sums, anonymous tuples, collections, boxes, builders, and tasks; a future type constructor
must be classified before the compiler builds. `C` may be a local, by-value/borrow/borrow-mut
parameter, or function result. An out parameter, global/constant, user native/extern signature, or
borrowed-place owning projection rejects; ordinary return and consuming match are the only transfer
paths. Closure/task captures and parallel elements/results reject separately. `request_stream`,
`read`, and `next` are Impure; the ownership-only `sse` transition and head/state getters are Pure.

`sse()` consumes the raw reader at its current logical body position and prevents later raw/SSE
mixing. `next` applies the WHATWG UTF-8, BOM, CRLF/LF/CR, comment, field, blank-line dispatch, data
join, persistent last-event-id, and retry rules. It interprets only the event stream: HTTP status,
media-type validation, redirects, reconnects, waits, and `Last-Event-ID` request construction remain
explicit caller policy. Stream accessors expose the latest id/retry state even when a control-only
block precedes completion. Event bytes are written into the supplied buffer in
`event || data || last_event_id` order; the three `str` fields are zero-copy views tied to that fresh
buffer generation, while `retry_ms` is inline Copy data. Exact capacity succeeds. ID/retry changes
in a control-only block commit at its blank line. A data-bearing block commits them atomically with
successful event publication; an output/body/framing/work/timeout/transport failure or incomplete
EOF rolls back only the pending block, preserving earlier control-only commits so reconnect state
cannot skip an undelivered event. A cumulative body-cap or event-output-cap excess is the stable
explicit HTTP receive-bound result `Error.Code(-1)`, with no partial publication and a closed
connection. Independently, one `next` scans at most the output capacity plus 262,144 de-framed
source bytes; comments, unknown fields, invalid retry lines, and control-only blocks consume that
allowance, and excess is `Error.Invalid`. The exact ownership, parsing, ABI, allocation,
validation-order, and acceptance ledger is `docs/impl/std-design/http.md` “Client streaming
receive.” This surface was implemented on 2026-08-30.

```text
request
response
header
method
status
client
server primitive
```

The server primitive streams a response via `http_stream` (SSE / chunked). `respond_stream` consumes
a **header-only** response builder (a bodied builder aborts — the body is streamed, not preset) and
**borrows** the request context: the connection is lifted into the stream and the context stays with
the caller, *spent* (its request views remain valid while streaming; a later `respond` on it is
`Err`). The head is **lazy** — validated immediately, written by the first `send` (or `finish`); until
then `reject` may answer with a complete normal response instead (the pre-stream 4xx window). A 1.1
client gets `Transfer-Encoding: chunked`, a 1.0 client close-delimited raw. `finish` is the sole
clean terminator (Drop closes without a terminal chunk — abrupt close is chunked's own truncation
signal).

```text
ctx.respond_stream(rb: response_builder) -> Result<http_stream, Error>  // consumes rb; borrows ctx (spent)
s.write_timeout_ns(timeout_ns: i64) -> Result<(), Error> // borrows s; 0 disables the per-write bound
s.send(chunk: bytes) -> Result<(), Error>       // one chunk frame, one write; send("") = no-op
s.finish() -> Result<(), Error>                 // consumes s; writes 0\r\n\r\n (framed) + closes
s.reject(rb: response_builder) -> Result<(), Error> // consumes s + rb; pre-first-send only:
                                                    //   discard the head, answer normally, close
```

An exclusively borrowed bound server accepts
`srv.accept_timeout_ns(timeout_ns: i64) -> Result<(), Error>` (Impure). Zero is
unbounded by default; negative input returns Invalid without changing the stored
value. One monotonic budget covers the next complete request acquisition,
including selection, admission, header/body reads, malformed-peer retries and
fd-pressure backoff. Expiry returns Timeout, drops selected incomplete input,
and preserves the listener and unselected parked peers. No partial context is
published. Native mode changes are checked and owner-local; a latched listener
later reset to zero uses clock-free indefinite readiness waits. Ordinary response
writes use the explicit bounded ordinary-response operation below or a configured
stream write budget. The exact platform and error contract is in
`docs/impl/std-design/http.md`.

`ctx.respond_timeout_ns(rb: response_builder, timeout_ns: i64) -> Result<(), Error>`
is Impure and consumes both context and builder on every runtime result.
The budget must be positive; zero/negative values return Invalid before output.
One monotonic deadline covers parking-lock acquisition, serialization, complete
output, partial writes/retries and native-mode restoration. Timeout takes
precedence over a simultaneous native result. Exact uppercase HEAD suppresses
body bytes while preserving Content-Length. Only complete success with restored
socket mode can reuse an otherwise eligible connection; all failures close it.
Arguments evaluate once in order, with ownership transfer after all complete;
eager exits keep ordinary cleanup. Existing response allocation/framing rules
remain. The full contract is in `docs/impl/std-design/http.md` and Plan241.

`ctx.peer_eof() -> Result<bool, Error>` is an Impure, non-consuming observation
on a bound HTTP request context. After admission it performs one nonblocking
one-byte peek, with no allocation, wait or retry. True observes incoming EOF,
including a peer send-half-close; false includes queued bytes or no event and
proves no liveness. Other native errors, including EINTR, use the ordinary Error
mapping. Request bytes/views, owner lifetime and keep-alive eligibility remain;
a probe may consume a pending socket error. Cancellation is caller policy.
The exact admission, buffered-data and race contract is in Plan243 and
`docs/impl/std-design/http.md`.

An exclusively borrowed bound stream accepts `s.write_timeout_ns(timeout_ns: i64)`
with `Result<(), Error>` and Impure effect. The default is zero (unbounded).
Negative input returns Invalid before state inspection/mutation; failure preserves
the stored value. Each later complete send/event/finish/reject write snapshots
one monotonic total budget, including head/framing, partial progress and retries.
Expiry wins over a native result observed at that deadline and returns Timeout.
Send timeout poisons; consuming finish/reject still closes once. Empty send and
committed raw HTTP/1.0 finish remain clock-free. The budget does not cover content
generation. The full platform/mode contract is in `docs/impl/std-design/http.md`.

---

## 18.3 pkg

`pkg` is the third-party / framework layer — DB drivers, web frameworks, and ecosystem libraries
that are deliberately **not** in `core`/`std`. The building blocks that make them easy to build *are*
in core/std (`bytes`, `buffer`, `builder`, `arena`, `json`, `reader`/`writer`, the `http` primitive,
`crypto`, `encoding`), so a `pkg` library is ordinary Align that needs no privileged surface.

`pkg.s3` prepares S3 SigV4 Authorization-header requests
from explicit borrowed credentials, endpoint, method, unencoded absolute path,
query/header fields, body and Unix nanoseconds. Its exact public records and
`request(...) -> Result<http_request, Error>` are owned by
`docs/impl/pkg-design/s3.md`. The independently owned
result composes with the caller's existing HTTP client or streaming receive.
Package validation returns `Error.Invalid` before allocation/crypto/setters;
there is no ambient credential, clock, endpoint or retry policy. The same capability
preserves explicit HTTP body presence: `.body(empty)` and `post(url, empty)` emit
`Content-Length: 0`, while unset bodies omit it. No second transport or error model
is introduced. The separately designed `presign(...) -> Result<PresignedRequest, Error>`
returns owned method/URL/required-header data with explicit `expires_seconds`
(1–604800), using query authentication and an unsigned body. Its exact Move
records, validation and canonical bytes are owned by
`docs/impl/pkg-design/s3-presign.md`; the accepted capability is implemented.

The implemented first-party packages in this repository are exactly nine vendorable subtrees:

```text
pkg.web            // the zero-copy REST framework (routing included; no separate pkg.router)
pkg.db             // the common driver surface: db.value, db.row, db.Driver, db.Error
pkg.db.sqlite      // driver submodule
pkg.db.postgres    // driver submodule
pkg.db.pool        // explicit fixed-capacity connection pool
pkg.frame          // bounded stable inner equi-join over typed codec columns
pkg.auth           // HS256, bounded Argon2id PHC, and opaque session tokens
pkg.kv             // synchronous plaintext RESP2 GET/SET/DEL client
pkg.unicode        // explicit Unicode 16.0.0 NFC to owned text
pkg.csv            // typed in-memory CSV direct-to-SoA decoder
pkg.ws             // RFC 6455 server routes over pkg.web HTTP Upgrade
pkg.template       // explicit HTML builder with default escaping
pkg.s3             // explicit S3 SigV4 signed HTTP request preparation
```

`pkg.kv` is one vendorable subtree with root `pkg.kv` and private implementation module
`pkg.kv.internal.resource`.
`pkg.csv` is one vendorable subtree with root `pkg.csv` and empty compiler-private descriptor
module `pkg.csv.internal.descriptor`.
`pkg.ws` is one vendorable subtree with root `pkg.ws`; it imports the public `pkg.web` boundary and
does not add another listener or router.

`pkg/db` is **one vendorable subtree with four public module boundaries**, not four independently
versioned packages; the root owns the semantic contracts and the closed internal resource dispatch,
and the driver submodules own connection construction and native options. Further drivers
(`pkg.db.mysql`, `pkg.db.odbc`, `pkg.db.duckdb`) and any ecosystem package (an RPC layer, a cloud
SDK, a model client) are ordinary third-party `pkg` subtrees on the same two path rules — the
language reserves no names for them.

A package is a **distribution-layer** concept, defined entirely by §17 "Packages": it is the module
subtree under `pkg/<name>/` (root `pkg/<name>.align` + optional submodules), discovered from imports
+ the filesystem with no manifest. Its edges obey the two package path rules from §17 — the
**`internal`** rule (a `pkg.web.internal.*` module is importable only from within `pkg.web`) and
**layering** (a `pkg/` module imports only `core`/`std`/`pkg`, never the consuming project). Calls
stay fully qualified (`pkg.web.get(...)`); there are no import aliases. Vendoring a package is copying
its subtree into `pkg/`; one version exists per tree by construction. Compiled-library distribution
(shipping an interface + objects instead of source) is enabled by the per-unit interface summaries
but stays a future packaging exercise — source-first, fully greppable dependencies are the default.

`pkg.frame` v1 is one data-oriented operation rather than a second schema or query system. It
defines `RowPair { left: i64, right: i64 }`, the tag-only
`JoinError { InvalidLimit, LimitExceeded }`, and exactly two functions:

```text
pkg.frame.inner_join_i64(
  left: codec.i64_column,
  right: codec.i64_column,
  max_pairs: i64,
) -> Result<array<pkg.frame.RowPair>, pkg.frame.JoinError>

pkg.frame.inner_join_str(
  left: codec.str_column,
  right: codec.str_column,
  max_pairs: i64,
) -> Result<array<pkg.frame.RowPair>, pkg.frame.JoinError>
```

Both return every matching source-row ordinal pair in left-row-major order and ascending right
ordinal within a left row. Duplicate keys produce that stable Cartesian product. The right input
is always the hash-build side; the implementation counts before one exact output allocation and
never exposes hash iteration order. I64 equality uses decoded scalar `==`; string equality is
byte-exact over the already validated UTF-8 ranges and confirms bytes after a hash collision.

`max_pairs` is required and admits exactly `0..=i64::MAX`. A negative value returns
`InvalidLimit` before either input is read or any allocation occurs. A right-build index whose
load-factor/capacity/byte arithmetic is not target-representable, or the first would-be pair beyond
the inclusive caller bound, i64 result length, or target-representable output byte range, returns
`LimitExceeded` without publishing output. OOM remains a hard abort. Inputs are Copy codec views
borrowed only for the call; the owned `array<RowPair>` retains only ordinals. Empty success is the
canonical empty array and allocates no output. The operation is Pure and has no ambient schema, hash seed,
configuration, I/O, or adaptive build-side choice.

There is no `Frame` wrapper, name-based column selection, materialized joined columns, query DSL,
filter/sort/aggregate surface, nullable/composite/bool/f64 key, outer join, parallelism, or spill in
v1. Callers use `codec.find` plus an explicit typed projection before the join, then consume the
ordinary result through the existing array/slice pipeline. The exact ownership, validation
precedence, inactive native ABI rows, and implementation closure matrix are fixed in
`docs/impl/pkg-design/frame.md`.

`pkg.auth` v1 is ordinary package composition over the shipped JSON, encoding, crypto, and time
representations. It defines one Copy policy record and five functions:

```text
pkg.auth.Argon2Policy { m_cost: i64, t_cost: i64, parallelism: i64 }
pkg.auth.encode_hs256(claims_json: str, key: slice<u8>) -> Result<string, Error>
pkg.auth.verify_hs256(token: str, key: slice<u8>, now_ns: i64) -> Result<string, Error>
pkg.auth.password_hash(password: slice<u8>, policy: pkg.auth.Argon2Policy) -> Result<string, Error>
pkg.auth.password_verify(
  password: slice<u8>,
  phc: str,
  maximum: pkg.auth.Argon2Policy,
) -> Result<bool, Error>
pkg.auth.session_token() -> string
```

HS256 keys are at least 32 bytes. Encoding accepts at most 8192 bytes of strict RFC 8259 unique-key JSON-object
claims, emits the fixed `{"alg":"HS256","typ":"JWT"}` header, and returns at most 11004 bytes.
Verification accepts at most
16384 token bytes, authenticates the original compact signing input before parsing JSON, pins
`alg=HS256`, rejects `crit`, and admits optional `typ` only as `JWT`. It returns the exact owned
payload JSON only after the authenticated payload is one unique-key object and optional integer-form
i64 `exp`/`nbf` NumericDate seconds admit the required nonnegative caller-supplied Unix `now_ns`.
Signature, valid-header policy, or time denial is `Error.Denied`; malformed/non-strict input,
including authenticated header JSON, is `Error.Invalid`. `json.doc` rejects raw C0 string bytes and
leading zeros.
There is no clock read, issuer/audience policy, algorithm selector, key lookup, or unauthenticated
JSON parse.

Password hashing takes an explicit `Argon2Policy`, generates a fresh 16-byte salt, derives a
32-byte Argon2id v19 tag, and emits exactly canonical
`$argon2id$v=19$m=...,t=...,p=...$<salt>$<tag>` with unpadded standard base64. Verification accepts
only that exact grammar and validates three caller-supplied inclusive cost maxima before one KDF;
a mismatch is `Ok(false)`, malformed/over-limit input is `Error.Invalid`, and the shipped native
Argon2 split remains provider/context/output-reserve `Error.Code(0)` versus derive-rejection
`Error.Invalid`. `session_token()` is exactly 32 CSPRNG bytes encoded as a 43-character
unpadded base64url string. All five functions are Impure, borrow their inputs only for the call,
and use ordinary string/buffer Drop without a zeroization promise. There is no new checked HIR,
native ABI, session store, password policy default, pepper, or ambient provider/configuration.
Existing capability collection is module-wide, so every `pkg.auth` import retains the complete
JSON/base64/HMAC/Argon2/random set and libcrypto, including session-only use.
The exact contract and implementation closure matrix are
`docs/impl/pkg-design/auth.md`. `pkg.auth` replaced the former `pkg.jwt` prototype outright; no
compatibility alias is retained.

The implemented `pkg.kv` v1 follows its accepted design as one synchronous plaintext RESP2
text-value client. Its
exact public types and signatures are:

```text
pkg.kv.client  // opaque Move resource; Drop is the only public close operation
pkg.kv.ClientOptions {
  connect_timeout_ns: i64,
  io_timeout_ns: i64,
  max_response_bytes: i64,
}
pkg.kv.SetCondition { Always, IfAbsent, IfPresent }
pkg.kv.SetOptions { condition: SetCondition, expires_in_ns: Option<i64> }
pkg.kv.Error { Invalid, Io(core.Error), Server(string), Decode, ResponseTooLarge, Protocol, Closed }
pkg.kv.connect(host: str, port: i64, options: ClientOptions) -> Result<client, Error>
pkg.kv.get(borrow mut owner: client, key: str) -> Result<Option<string>, Error>
pkg.kv.set(
  borrow mut owner: client,
  key: str,
  value: str,
  options: SetOptions,
) -> Result<bool, Error>
pkg.kv.delete(borrow mut owner: client, key: str) -> Result<bool, Error>
```

There are no defaults. `connect` requires, and validates in order, a nonempty host without U+0000,
port `1..=65535`, connect timeout `1..=86400000000000` ns, I/O timeout in the same range, and
response cap `0..=536870912`, all before DNS, allocation, or socket work. The cap is inclusive for
a GET bulk or owned error payload; every non-error control line has a separate 64-byte cap. The
endpoint, per-address connect timeout, per-blocking-read/write I/O timeout, and response cap are
all caller-explicit. The connect timeout records a fresh monotonic start and positive budget for
each usable post-DNS address, not DNS or the whole list, and forms no overflowable absolute
deadline. Its shared prerequisite checks nonblocking installation and blocking restoration, closes
and advances on failure, rounds each positive `poll` remainder up to milliseconds, rechecks an early
zero, and lets immediate/readiness results win. Usable addresses are attempted in resolver order
only after successful resolution. A nonzero `getaddrinfo` result returns first:
`EAI_NONAME`/`EAI_NODATA` becomes `Io(core.Error.Invalid)`; every other EAI uses
`encoded := AL_CODE.saturating_add(eai.saturating_abs())` and becomes
`Io(core.Error.Code(encoded - AL_CODE))`. The connection output stays null, and no socket is
attempted. For a successful empty/all-skipped list,
the substrate returns `AL_INVALID` and package source returns `Io(core.Error.Invalid)`; otherwise
first success wins and an all-failed list returns the last socket/connect/mode status. Either
receive- or send-timeout installation failure retires and closes the selected unpublished
connection and does not try another resolved address; a send failure may have changed receive before
close. The I/O timeout rounds positive ns up to a
normalized microsecond `timeval` and covers one blocking wait for progress, not a whole command;
kernel scheduling may return later than either logical/option deadline. Each key/value admits
`0..=536870912` UTF-8 bytes, including embedded NUL/CR/LF. `SetOptions` has no default: `Always`,
`IfAbsent`, and `IfPresent` map to no condition, `NX`, and `XX`; `None` requests persistent SET and
therefore removes an existing TTL, while `Some(ns)` requires `1..=i64::MAX` and emits checked
`PX ceil(ns / 1000000)`. The two option records and condition sum are Copy and Pure. `Error` is
Move only because `Server` contains an owned string. Empty GET/`Server` strings use canonical
`{null, 0}` with no final result buffer; a nonempty result owns one. Its other variants allocate
nothing.

The same socket conversion reaches `std.http`. `process.command` shares the poll conversion and
likewise uses monotonic start-plus-budget arithmetic for the complete positive-i64 range while
retaining its existing post-syscall timeout-wins order. Every consumer preserves its zero-timeout
behavior.

The three commands emit only canonical uppercase bulk-array RESP2 `GET`, `SET`, and single-key
`DEL`. GET returns an owned `Some(string)` or `None`; SET returns whether exact `+OK` or an admitted
conditional null reply applied the write; DEL admits only a signed-i64 integer whose value is zero
or one. Inputs are borrowed only for the call. The opaque client owns one TCP connection and
package state plus one retained non-owning reader and writer shell; a successful connect retains
exactly those four allocations. It is Move, non-Copy, and accepts exactly one call-bounded
`borrow mut` operation at a time. A complete bounded grammar-valid Simple Error payload admits
NUL/invalid UTF-8 but excludes CR/LF; CRLF is its sole terminator. It is classified only after
grammar/cap/framing/trailing validation: UTF-8 becomes `Server(string)` and non-UTF-8 becomes
`Decode`; a CR/LF violation is `Protocol` and retires the client. A complete framed non-UTF-8 GET
likewise yields `Decode`. These consume one whole response
and leave it reusable. `Io`, `ResponseTooLarge`, `Protocol`, and first-reply EOF as
`Closed` retire it before returning; every later operation returns `Closed` without I/O. `Invalid`
precedes I/O, cleanup never replaces a selected terminal package error, and Drop closes/frees the
owner at most once. A malformed private resource record is not a `Closed` producer: any public
operation or Drop reaches the explicit existing `ProcessAbort` dependency before native I/O or
untrusted pointer access.
All four operations are Impure. The per-unit resource record pins `client`, empty type parameters,
arity zero, representation version one, `__align_resource_drop$pkg.kv$client`, and
`b"align-res-drop-1"`. Existing cache scope remains exact: any own-source byte edit misses its
frontend; a public interface edit misses transitive reverse dependencies, and
a private dependency-body edit rebuilds that dependency and relinks while unchanged consumer
frontend/objects hit; a semantic no-op may re-hit its structural object.

V1 sends no PING, AUTH, SELECT, or HELLO and provides no TLS, RESP3 negotiation, generic command or
reply value, pipeline, reconnect, redirect, replay, or hidden retry. It relies on the server's
default RESP2 mode. Ordinary package source owns framing and parsing; no language builtin or
checked-HIR/MIR operation is added. One package-internal, source-reachable runtime row is active:
`align_rt_tcp_conn_set_io_timeout: i32(ptr, i64)` installs both socket I/O timeouts and reuses ABI
shape A04. It returns `AL_INVALID` for null then out-of-range
input before fd access. Every non-null compatible caller supplies one live, unfreed, exclusively
held connection with no live reader/writer shell derived from it and no other value retaining one at
entry, and excludes read/write/configuration/reader-or-writer construction/free/Drop overlap. From
pre-armed option state
`{R0,S0}` and requested `T`, receive failure leaves `{R0,S0}`, send failure leaves `{T,S0}`, and
success leaves `{T,T}`. The row never rolls back, closes, or consumes; either option failure requires
caller retirement, forbids later read/write/configuration/reader-or-writer construction/retry, and
requires one later free/Drop, while success preserves usability. A later exclusive overwrite is
compatible only after all success-derived shells and retaining values Drop. The package closes
either failure on its fresh unpublished connection before shell construction.
Compiler registry recognition of the fixed symbol supplies typed extern compatibility, collision,
and reachability. Package source imports `std.process`, maps native status
zero to success, `1..=4` to the four builtin error categories and `>=5` to `Code(status-5)`, and
exhausts invalid-negative/admitted-negative/zero/positive/oversized reader counts against raw
buffer-view length and pointer representation with checked i32 narrowing. Invalid-negative and
oversized-positive abort before reading that header. Negative/zero requires
zero length and never dereferences either empty pointer form; positive requires exact length and a
non-null pointer before typed-slice construction. Impossible
status/count/view-length/view-pointer/output products call the existing
`process.abort()` before parsing or publication and retain keyed `ProcessAbort`. SIGPIPE safety
hardens the existing connection-derived `writer` in place: its unchanged write row keeps complete partial-write/EINTR/timeout behavior but
uses `MSG_NOSIGNAL` or checked `SO_NOSIGPIPE`; both slice and builder overloads reach that path,
while file and standard-stream writers keep their existing path. No writer ABI identity or count
changes. The timeout substrate and writer hardening are separate prerequisite capabilities; the
new row landed with its package consumer. The revised
accepted ledger, ownership/cleanup rules, wire goldens, error precedence, and closure matrix are
`docs/impl/pkg-design/kv.md`; its first independent review found contract gaps and a fresh complete
review found four remaining native/wire boundary gaps. The next complete review found two P3
consistency gaps in the timeout action lists and malformed-state error partition. The following
review found one remaining P2 in the pre-existing-derived-shell entry state, and its repair review
found one P3 in the recursively reachable reader/writer/logger carrier owner graph. A fresh complete
review accepted the fifth repair with no P0–P3 finding; implementation then shipped the accepted
package source and runtime row together.

`pkg.unicode.version() -> str` returns static `"16.0.0"`.
`pkg.unicode.nfc(input: str) -> Result<string, Error>` explicitly normalizes UTF-8
with Unicode 16.0.0 NFC into an independent owned string. Input and its arena are
not retained; empty input allocates nothing. Scratch and output allocations are
fallible: unrepresentable extents return `Error.Invalid`, allocator refusal returns
`Error.Code(ENOMEM)`. Embedded NUL/noncharacters/unassigned scalars are accepted.
The Pure operation changes no implicit conversion, equality, ordering or locale
behavior. The canonical vendorable package and private bridge are specified in
`docs/impl/pkg-design/unicode.md`; Plan191 owns ABI, data identity and conformance.

The implemented `pkg.csv` v1 surface is one typed in-memory decoder:

```text
pkg.csv.Header { Present, Absent }
pkg.csv.LineEnding { CrLf, Lf }
pkg.csv.DecodeOptions { header: Header, line_ending: LineEnding, max_rows: i64 }
pkg.csv.Error { Invalid, LimitExceeded }
pkg.csv.decode<R: SoaPlain>(
  input: str,
  out: region,
  options: DecodeOptions,
) -> Result<soa<R>, Error>
```

There are no defaults or ambient dialect settings. `R` is inferred from the expected result and
uses the complete existing `SoaPlain` domain with no CSV-specific schema-count cap; explicit AoS
record layout does not affect SoA columns. `Header.Absent` maps an exact-width document by
declaration order. `Header.Present` consumes one 1..=1024-field header whose decoded names are
nonempty and byte-unique, maps every declared field exactly once by byte-exact name, admits extra
unique columns, and grammar-validates without converting those extras. `LineEnding` explicitly
selects CRLF or LF outside quotes; mixed separators and lone CR are invalid. One UTF-8 BOM is
stripped only at absolute byte zero. Quoting follows the RFC 4180 record model, including doubled
quotes and embedded quoted line breaks; spaces, NUL, and non-ASCII UTF-8 remain data.

Integer, float, bool, and char fields use the fixed full-cell lexical grammars in the package
ledger; empty is admitted only for `str`. `max_rows` is an inclusive nonnegative data-row bound.
For a schema wider than 1024, Absent mode remains valid while Present cannot cover every declared
field within its physical-header cap. Invalid options, grammar, header identity, width, and selected conversion return `Invalid`; the
1025th header column, first complete otherwise-valid row beyond the bound, or unrepresentable exact
layout returns `LimitExceeded`. OOM and impossible private statuses abort. The raw ABI validates
complete UTF-8 before CSV parsing and returns private `-1` for invalid bytes. An allocation-free
decode pass then validates the document. A zero-row success returns canonical `{null, 0}` without allocation;
otherwise the second decode pass allocates one exact arena block and fills SoA columns directly, with no
AoS intermediate or transpose. Clean `str` cells borrow input spans; only fields
containing doubled quotes are decoded into the output block. Primitive-only results depend on
`out`; results containing `str` depend on both `input` and `out`. An implicit borrow of an unbound
owned `string` input retains its existing synthetic owner at `Frame` through every value-carrying
control wrapper and cannot escape that frame. Error leaves `out` unchanged. Compiler-produced
descriptors inherit unique names from checked record formation; the runtime validates and hashes
each descriptor once, retains the pinned value in `CsvField.name_hash`, and performs no uncapped
descriptor-to-descriptor uniqueness scan.

The decoder remains Pure for sequential use. Its explicit destination `region` is non-Send,
however, so a `spawn` or `par_map` worker cannot receive `out` directly or through a nested captured
function value. Worker-transfer provenance follows callable environments and helper summaries;
rejection occurs before worker publication, MIR, generated identity, runtime call, or allocation.

The implementation must add one checked `CsvDecode` HIR/MIR operation and reserved keyed ABI shape
A123 atomically with canonical package admission and owner tests. Abstract generic checking uses a
discarded parameter-shaped HIR form; only a concretely rechecked monomorph reaches emitted HIR/MIR.
The design alone activates none
of them and does not change shipped package or runtime inventories. Streaming, encoding, files,
dialect inference, dynamic/owned rows, nullable columns, and recovery remain outside v1. Exact
grammar, conversions, precedence, lifetime, cache identity, ABI reservation, and closure matrix:
`docs/impl/pkg-design/csv.md`.

The implemented `pkg.ws` v1 surface is one RFC 6455 server route over `pkg.web`:

```text
pkg.ws.Message { Text(string), Binary(array<u8>), Close(pkg.ws.Close) }
pkg.ws.Close { code: Option<i64>, reason: string }
pkg.ws.route(pattern: str, protocols: slice<str>,
  pump: fn(pkg.web.types.Ctx, http_upgrade, string) -> Result<(), Error>)
  -> pkg.web.types.Route
pkg.ws.receive(borrow mut connection: http_upgrade, max_message_bytes: i64)
  -> Result<pkg.ws.Message, Error>
pkg.ws.send_text(borrow mut connection: http_upgrade, text: str) -> Result<(), Error>
pkg.ws.send_binary(borrow mut connection: http_upgrade, data: slice<u8>) -> Result<(), Error>
pkg.ws.close(connection: http_upgrade, code: i64, reason: str, timeout_ns: i64)
  -> Result<(), Error>
```

There are no defaults. `route` produces a GET Upgrade row in the same Copy route table as Respond
and Stream handlers; routing, middleware, 404/405 behavior, request views, explicit workers, and
`SO_REUSEPORT` remain owned by `pkg.web`. Protocol lists contain unique nonempty RFC tokens.
Construction remains Pure: the package supplies a Pure total validator which `pkg.web.serve` runs
during existing pre-bind route validation; an invalid list aborts before bind or radix-tree
construction. An empty list selects no subprotocol; otherwise the first server-list entry offered
byte-exactly by the client wins and no match rejects the handshake. The router admits only exact
GET to this row;
other methods retain ordinary 404/405 behavior. After middleware Proceed, the HTTP prepare callback
defensively rechecks GET, requires HTTP/1.1 with no parser residual, then validates empty body, one
Host/key/version, all repeated token rows, canonical 16-byte base64 key, and version 13 before
producing the header-only 101. The lower transfer boundary repeats the version/residual checks and
validates complete response-header syntax before producing bytes. It computes the exact wire-head
length with checked addition, allocates one exact head plus the handle shell before fd transfer, and
counts their peak coexistence with builder-owned header storage; OOM therefore occurs before any
wire byte. The three header queries and readiness getter hard-abort detectable malformed native
context/view shapes before reference or slice formation and invalid token bytes before scanning,
rather than returning ordinary zero/false. The
SHA-1 accept proof is private package source and adds no public crypto operation.

`http_upgrade` is a protocol-neutral `std.http` Move handle published only after a validated and
fully written HTTP/1.1 101. The request context stays spent but alive, retaining its views for the
pump. The raw handle may be a same-frame local or a by-value/borrow/borrow-mut parameter. The only
tagged carrier is one unnested same-frame `Result<http_upgrade, E>` local whose complete `E` graph
contains no upgrade handle; it may come from the constructor or `map_err` and be consumed by `?`,
`else`, or `match`. It may not be a parameter, field, capture, return, or any Option/reversed/nested
Result, aggregate/collection/box/global/out/extern/task/parallel carrier. Canonical type-record-v3
leaves are `Ty::HttpUpgrade=71` and `Scalar::HttpUpgrade=47`.
Exact read into a caller buffer, write-all, one strict positive cumulative monotonic deadline,
shutdown, and close-only Drop are Impure; read/write failure closes and stores one sticky builtin
`Error`. After shutdown, read/write/deadline return `Error.Invalid` without mutation, clock access,
or I/O; repeated shutdown is idempotent. Caller argument invalidity precedes handle state. The
deadline budget is never reset by another call, partial transfer, or frame. Linux writes use
`MSG_NOSIGNAL`; macOS/iOS admits an accepted socket only after checked `SO_NOSIGPIPE`, closing it
once and returning the mapped accept error before request publication if installation fails.

Receive requires an explicit inclusive `0..=536870912` message bound and returns one complete owned
Text/Binary message or peer Close. Each call also has a fixed 1048576-byte source-work allowance:
exact masked-header bytes and control payload bytes are charged before their reads, so zero-length
continuation and Ping/Pong floods terminate with 1009 without reading the rejected next unit. It
accepts RFC fragmentation and interleaved control frames,
requires client masking and minimal 7/16/64-bit lengths, answers Ping with identical Pong, consumes
Pong, validates Text and Close UTF-8, and echoes a valid Close before server shutdown, except that
client-only code 1010 receives an empty Close acknowledgment while its original code/reason is
returned. Protocol,
text, and bound failure best-effort send 1002, 1007, and 1009 respectively, then close; a transport
failure while fulfilling that reply wins. The fixed 512 MiB payload cap, 32 KiB scratch, simultaneous
old/new builder growth, Text staging/result allocations, and a 128-byte shell budget have an exact
64-bit producer-requested live-heap ceiling of 1073774720 bytes, excluding allocator metadata and
owned by a resource probe. Server data frames are unmasked and
FIN-complete. A payload up to 16384 bytes is copied behind its header for one write; a longer one is
borrowed without copying. Server-initiated close validates the pinned sendable IANA code set and a
123-byte reason, installs an explicit positive cumulative deadline, waits for peer Close while
answering Ping without resetting that budget, then performs the server TCP close. Client mode,
HTTP/2, extensions/compression, raw frames,
standalone serving, async/background heartbeat, and connection registries are outside v1.

Implementation activated the third web handler variant, three repeated-header/token queries, one
version/residual readiness query, checked 101 transfer, upgraded transport operations, package
source, and eleven runtime keys in one closure-matrix boundary. Every key reuses an existing ABI shape,
preserving its empty curated LLVM function-attribute set rather than adding `nounwind` to shared
shape identity; the Rust C exports still do not unwind across C, and A124 remains unused. Exact
surface, validation order, frame/close grammar,
allocation, ABI, and closure matrix: `docs/impl/pkg-design/ws.md`.

The implemented `pkg.template` v1 surface is one escape-by-default HTML text builder:

```text
pkg.template.html_builder  // opaque Move resource
pkg.template.html() -> html_builder
pkg.template.write(borrow mut output: html_builder, value: str)
pkg.template.raw(borrow mut output: html_builder, value: str)
pkg.template.to_string(output: html_builder) -> string
```

`write` maps exactly `& < > " '` to `&amp; &lt; &gt; &quot; &#39;`, reusing the one table
owned by `encoding.html_escape`, and copies all other valid UTF-8 bytes unchanged. Its result is
safe as element text or as the complete contents of an already-quoted attribute; it does not make
unquoted attributes, URL schemes, event handlers, CSS, JavaScript, comments, or constructed names
safe. `raw` is the sole public unescaped append and therefore the explicit trust boundary.

The opaque resource never exposes its ordinary builder or a partial view. `html` creates one empty
Move owner, both append operations borrow it mutably and allocate no temporary escaped string, and
`to_string` is the sole finisher: it consumes the owner and transfers the allocator-compatible
payload into an owned string without a copy. Unfinished Drop frees shell and payload once. There
are no recoverable errors. The exact-compatible native boundary requires a live exclusively
accessed constructor-owned shell; its payload is disjoint, allocator-compatible, and valid UTF-8.
It validates detectable state, complete input UTF-8, and shell/payload aliasing before mutation;
checked length overflow and OOM abort. Recursive ownership includes the shipped source-formed fixed
arrays of Move records, and generic interface/monomorphization paths preserve the same identity and
Drop. Plain language `template "..."` remains the one scalar formatter and does not gain escaping.

The implemented canonical package has root `pkg.template`, empty compiler-private descriptor module
`pkg.template.internal.descriptor`, and private resource-hook module
`pkg.template.internal.resource`. The otherwise-reserved `template` token is contextual only as a
noninitial dotted path segment in module/import/type/value paths; expression-head `template` plus a
string remains the existing template form, while bare and other keyword identifiers stay rejected.
Four checked HIR/MIR operations plus one Drop call reuse A47/A73/A83/A62 and their empty curated
LLVM attributes. The implementation activates five keyed and
source-reachable rows, producing 347 keyed, 365 base, 372 allocation-probe, 369 parallel-probe, and
376 maximum records while A124 remains unused. Contextual templates, components/includes, reflection, streaming/arena forms,
HTML parsing/sanitizing, and URL/CSS/JavaScript encoders remain separate consumer-backed work.
Exact accepted ledger and implementation closure matrix:
`docs/impl/pkg-design/template.md`.

**Implemented first-party packages** (developed in this repo and distributed with the system as
vendorable subtrees) live at the same depth as any other `pkg` — `pkg.web` is the flagship.
A proposed package joins that set only when its source ships. First-party packages are
ordinary pkg-layer code, never ambiently resolvable: a consumer copies `pkg/web/` into their project
exactly as they would a third-party dependency.

---

# 19. Example

```align
module main

import core.json
import std.fs
import std.io

User {
  id: i64,
  name: str,
  active: bool,
  score: i32,
}

pub fn main(args: array<str>) -> Result<(), Error> {
  arena {
    data := fs.read_file(args[1])?
    users: array<User> := json.decode(data)?

    total := users
      .where(.active)
      .score
      .sum()

    out := builder()
    out.write("active score: ")
    out.write_int(total)
    out.write("\n")

    io.stdout.write(out)?
  }

  return Ok(())
}
```

---

# 20. Positioning

```text
Explicit allocation and Result-based error handling
Checked ownership, borrows and inferred lifetimes
Unsafe operations marked in source
Native AOT compilation and data-oriented collection operations
Restricted syntax intended to make handwritten and generated code easier to inspect
```

---

# 21. One Sentence

Align is a data-oriented AOT language designed to align human intent, AI generation, compiler optimization, and modern hardware.

### Nameable HTTP listener

`http_server` names the existing nullary Move listener type. Owning helper
parameters/returns, record fields and existing Option/Result carriers use the
ordinary transfer and Drop rules. `accept` permits a shared borrowed local;
configuration requires owned or exclusively borrowed authority. A record field
can be passed to a shared helper; direct method receivers still require locals.
Accepted contexts own their connections independently of the listener binding.
No capture, partial exclusive borrow, collection or runtime ABI rule changes.
The exact contract and acceptance owners are in
`docs/impl/249-http-server-nameability.md`.

`ctx.view() -> http_request_view` exposes a Copy, non-owning request view.
Creation requires a live context local/field; it copies one pointer and allocates
nothing. The view offers `method`, `path`, `body`, `headers`, `upgrade_ready` and
`peer_eof` with the owner's existing signatures/effects; derived views inherit
its exact owner generation. It grants no response, mutation or ownership
transfer authority. Named helpers, record fields and ordinary Copy captures
preserve that provenance; scalar payload/element and callable-formation rules
are unchanged. Synchronous capture allocates nothing. Structured tasks retain
existing group allocation and protect the backing owner through their covering
join, including against non-consuming `respond_stream`/`respond_upgrade` fd
transfers. Sequential byte views survive those transfers; EOF observation then
returns `Invalid`. The existing by-value capture model is unchanged. Exact
contract: `docs/impl/250-http-request-views.md`.


### HTTP client package composition — implemented

`http_client`, `http_request`, and `http_response` name the existing distinct
Move owners. The implementation supports by-value/borrowed helper
boundaries and ordinary recursive owning carriers together. Client network operations accept shared `borrow`; client configuration and
request setters require `borrow mut` on borrowed receivers. Response inspection accepts shared borrows; request serialization remains an
internal codec observed through sent bytes. A value-carrying `if` can select a
bound owner under the general Move rule; use after a possible move is rejected. Response views and
dependent streams retain their exact owner roots through imported helpers.
This adds no transport, allocation, retry, or runtime ABI policy. The exact
surface, exclusions, persistence tags and closure matrix are owned by
`docs/impl/std-design/http-client-composition.md`.

### Borrowed views of Move elements

An existing contiguous AoS record array can be borrowed as `slice<Record>`, even
when the record is Move. Existing owned-string arrays can be borrowed as
`slice<string>`. Annotation, argument and field coercion, range slicing and
re-slicing use the same Copy slice header; they allocate and copy no elements.
Fixed arrays admit a literal, named local, parameter, or recursively selected
field place as stable storage; arbitrary temporary receivers remain rejected.
Owning collection formation and other specialized collection forms are unchanged.

`view[i].field` reads Copy leaves and projects owned string leaves as `str`.
`slice<string>[i]` likewise produces `str`. An entire Move record is addressable
only as the immediate argument to an explicit shared `borrow` parameter under
the existing borrowed-payload classifier and stable-local/field-place rules. A
Move field of an indexed AoS record may also be passed directly to that shared
parameter: `inspect(rows[i].policy)` addresses the selected field in caller-owned
storage. The receiver must be a stable local or field place, the complete index
and field path are checked once, and no field value, cleanup bit, clone, or owner
transfer is created. Ordinary slice/dynamic AoS record views accept a checked runtime
index; a fixed `StructArray` uses its static element path and therefore requires an
integer-literal index (the existing fixed-resource exception remains unchanged).
By-value reads, `borrow mut`, temporary or nested-index bases, and other unsupported
collection layouts remain rejected.
Whole Move-value loads, mutable element borrows, writes and materializing or
by-value pipeline consumers remain rejected. Explicitly cloning a projected
`str` produces an independent owned string.

Views retain the backing allocation and its transitive borrow roots. The slice
header slot is independently reserved from before indexed shared-call argument
evaluation until the call; replacing it with a shorter slice of the same source
is still invalid during that interval. Returning a view propagates backing
lifetimes, not the lifetime of the copied header. Source invalidation and arena
escape follow existing rules. Receivers and indices/bounds evaluate once in
source order; early termination performs no later bounds check or action.

### Retained directories and raw entry names

`import std.fs` exposes three retained Move owners, `fs.directory`, `fs.dir_cursor`
and `fs.watcher`.
`fs.open_directory(path: str) -> Result<fs.directory, Error>` opens a retained,
no-follow directory. `directory.cursor() -> Result<fs.dir_cursor, Error>` creates
an independently positioned stream that survives directory Drop. Exclusive
`cursor.next() -> Result<Option<fs.dir_entry>, Error>` returns an owned raw basename,
then cached None at EOF or a cached Error after a native read failure. Only `.`
and `..` are omitted; there is no sorting, UTF-8 filtering or implicit metadata.
`fs.dir_entry` is the ordinary Move record `{ name: array<u8> }`.

`fs.watch(path: str) -> Result<fs.watcher, Error>` retains the directory
under the same no-follow rules and scans its immediate children as a baseline.
Exclusive `watcher.next() -> Result<fs.watch_event, Error>` blocks for one
observed change. The ordinary Move record holds `path: array<u8>` (a raw
basename owned independently of the watcher) followed by `kind: fs.watch_kind`,
a Copy sum with payload-free Created, Modified and Removed cases in that order.
Both calls are Impure. Native failure during next is terminal and cached.
Changes can coalesce or disappear between observations. No initial events,
recursion, symlink traversal or complete history are provided.

All methods borrow a named local receiver for the call and retain no input.
An owned cursor or watcher advances internally. A borrowed helper needs `borrow mut`
for next. Temporary and field-path method receivers remain excluded. Ordinary
record/sum/Option/Result transport uses existing Move cleanup; direct opaque
collections, tuples, boxes, globals, captures, parallel and FFI transport remain
excluded. Drop closes owners without deleting directory entries.

Directory relative methods accept `bytes`: `metadata_at` returns `fs.metadata`,
`open_dir` returns `fs.directory`, `open_read` and `open_read_single_link` return
`reader`, and `create_new` returns `writer`, each inside `Result<_, Error>`.
`create_dir(path: bytes, mode: u32)`, `remove_file(path: bytes)`, and
`remove_dir(path: bytes)` return `Result<(), Error>`. Creation is exclusive and
one-level; create_new requests 0666 under normal umask/ACL rules. Failed publication
closes the new descriptor without rollback unlink. Removal is nonrecursive;
remove_file unlinks a symlink itself and remove_dir requires an empty directory.

Both root and relative paths reject NUL, empty/repeated/trailing components, `.`
and `..` components before I/O. Root alone additionally accepts `.` and `/`, an
optional leading slash, and requires UTF-8. Relative paths cannot be absolute and
accept arbitrary non-NUL bytes. Ancestors are admitted without following symlinks;
readers additionally require regular-file kind and descriptor identity revalidation.
The single-link form requires descriptor link count one before publication.

`directory.available_space() -> Result<i64, Error>` observes nonnegative available
bytes using `fstatvfs` on the retained descriptor on Linux/macOS. It multiplies
the native non-privileged available-block count by the fundamental block size
(`f_bavail * f_frsize`); zero is valid, while a zero block size or an unrepresentable
byte count returns Invalid. Native failures keep the existing Error mapping.
The shared call allocates no Align/Rust heap storage and its Copy result survives
owner Drop. It neither reserves storage nor promises writability or later write
success. Native quota, container, remote and shared-volume accounting limitations
remain; there is no extra quota query, pathname lookup or fallback. Observations
can change immediately and native queries may block. Exact admission and ABI are
in [plan 162](docs/impl/162-retained-directory-available-space.md).

Directory, reader, writer and file each expose `metadata() -> Result<fs.metadata,
Error>` and `set_mode(mode: u32) -> Result<(), Error>` on the descriptor. Mode is
0..07777; invalid bits fail before I/O, and named creation checks path before mode.
Metadata does not change position or flush buffers. The ordinary Copy record has
fields, in declaration order: `kind: fs.entry_kind`, `device: u64`, `inode: u64`,
`links: u64`, `mode: u32`, `size: i64`, `modified_seconds: i64`,
`modified_nanoseconds: u32`, `changed_seconds: i64`, `changed_nanoseconds: u32`.
The Copy sum `fs.entry_kind` has payload-free Regular, Directory, Symlink, Other
variants in that order. Metadata conversion is checked, nanoseconds are below
1,000,000,000, and changed time is ctime rather than creation time. All operations
are Impure and use the existing Error model. Observations grant no snapshot,
writability, source immutability or identity-conditional deletion guarantee.
The exact validation precedence, ownership, platform/race limits and ABI are in
[the retained byte-tree ledger](docs/impl/45-retained-byte-tree-plan.md).

### Ordinary-path regular-file admission

`fs.open_regular(path: str) -> Result<reader, Error>` is Impure and supports Linux/macOS.
It resolves ordinary relative/absolute paths, dot components and symlinks. It opens read-only
with nonblocking admission, checks the opened descriptor is a regular file, restores blocking
mode and returns that same descriptor as an owned reader. Non-regular objects return
`Error.Invalid` without waiting for a FIFO writer; ordinary open errors retain the existing
mapping. UTF-8 and embedded-NUL validation precede filesystem operations. An empty path keeps
ordinary OS error mapping. No entry is created or content written. The result retains no path
lifetime; existing reader Drop closes its close-on-exec descriptor. Pathname replacement may
select either object at open, but only the selected regular descriptor can be returned.
This is not a sandbox, a stable-content guarantee or an interruptibility guarantee for remote
filesystem operations. Application code owns admission policy beyond regular-file kind.
