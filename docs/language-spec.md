# Align Language Specification v0.1 (Summary)

A summary of `draft.md` (the authoritative detailed spec). For detail and the latest version, always refer to `draft.md`.

**R69–R76 provider implementation:** [R69–R76 plan 54](impl/54-r69-r76-prerequisite-batch-plan.md)
specifies retained link/followed-metadata/access/symlink operations, real UID/GID,
owned UTF-8 replacement decoding and one-shot SHA-1. Existing directory/cursor
owners gain shared projection only; borrowed string slicing retains its Str
view. The plan fixes the exact signatures, ownership, errors and platform limits.
Self `access` is supported on Linux/macOS. Strict relative `access_at` supports
Linux; macOS returns `Error.Code(ENOTSUP)` after complete path/mask validation
and before filesystem work. Unsupported is an error, distinct from a completed
negative permission observation (`false`). The plan records platform evidence.

Explicit CPU selectors reject missing, empty, unknown, embedded-NUL and
wrong-architecture names before artifact work. LLVM validates names for the
selected architecture. `emit-llvm` and `explain-opt` use the selected profile's
pipeline, code-generation level and size attributes; raw IR precedes optimization
but includes those attributes. `explain-opt` reports per-unit observations with
runtime LTO off; it does not describe a linked ThinLTO executable.

## Purpose

Align is an AOT-compiled language designed to align the following.

* Human intent
* AI-generated code
* Compiler optimization
* Modern hardware

What Align prioritizes:

```text
Less code
Predictable performance
Compiler-friendly design
Data-oriented programming
```

## Core principles

* One way to do the same thing
* No hidden allocation
* No hidden error
* No hidden side effect
* No hidden parallelism
* No hidden `unsafe`
* Data-oriented by default
* Cache-friendly by default
* SIMD-friendly by default
* AI-friendly by default

## What it includes

### Types

```text
bool

i8 i16 i32 i64
u8 u16 u32 u64

f32 f64

char

str
string
bytes
buffer
builder

Option<T>
Result<T,E>

(T, U, ...)   // anonymous tuple; multi-value return = returning a tuple

array<T>
slice<T>
[T; N]       // fixed inline array; N is an unsuffixed decimal u32 literal

vecN<T>
maskN<T>
bitset        // borrowed packed bits
```

`()` is unit and `(e)` is grouping, so a **tuple has arity ≥ 2**. Its ownership derives from its
elements (Move if any element is Move), exactly like a struct.

Existing flat tuples are admitted in `Option`, either `Result` payload, user sums,
ordinary record fields, and Align function-value parameters/returns. Element order,
source lifetimes, and recursive Drop are preserved without implicit allocation or
cloning. Tuple elements, collection elements, boxes, globals, native signatures,
and shared borrowed Move-payload projection keep their existing restrictions.

`[T; N]` names the same fixed inline array inferred for an array literal. It is valid in every type
annotation position. `N` is part of the structural type and is not an expression or const generic.
The written `;` is required on the same logical line; a newline cannot replace it, and explicit
semicolons continue to terminate statements elsewhere.
Existing placement gates still reject aggregates at unsupported native extern/raw boundaries.
The literal must have exactly `N` elements; `[]` constructs `[T; 0]`. A struct field contains all
`N` elements inline, with no header, builder, heap allocation, or runtime allocation call. A fixed
array may be rooted in a named local, parameter, or recursively selected field place for indexing,
slicing, length, pipelines, and authorized mutation; a field slice borrows the containing storage.
Owned `string` elements are admitted: `[string; N]` is Move even at N=0. Elements are evaluated
once in order; completed payloads retain exactly one cleanup owner through partial failure. Whole
moves null the source, Drop frees the live payloads once in index order, and whole local/field
replacement stages the RHS before old Drop. Exact self-replacement preserves the owner. Indexing
borrows `str`; ranges/coercion produce read-only `slice<string>`. Views retain source/payload roots
and reject use after move, replacement, destruction or overlapping exclusive access. Indexed
String writes, implicit clones, `slice<str>` conversion and other Move consumer/capture widening
are excluded. Other unsupported owning/nested element forms and arbitrary temporary receivers
remain rejected. Exact contracts: plans 73 and [164](impl/164-fixed-owned-string-arrays.md).

`rows[row].path.fixed[index]` also accepts a fixed field whose complete type is
independent Copy data, including already-formed independent Copy record elements.
It evaluates and copies the existing complete field value before evaluating the inner
index, exactly as `fixed := rows[row].path.fixed; fixed[index]`. Outer bounds precede
inner effects; the inner signed bound uses N. The independent result can outlive parent
replacement or retirement. Chained ordinary record fields use the same snapshot.
No allocation, retained view, ownership transfer or indexed write is introduced;
views, owners, pointers and callables in the complete field remain excluded, even at N=0.
Direct indexed-field slicing and other arbitrary fixed-array expressions still require
a stable binding. [Plan232](impl/232-indexed-fixed-field-values.md) owns this value composition.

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
control/producer refusals remain; [plan165](impl/165-fixed-dynamic-array-elements.md) fixes the
exact supported boundary.


### Integer literals

Decimal, or base-prefixed `0x` (hex) / `0o` (octal) / `0b` (binary); `_` may separate digits in any
base. A literal's width is inferred from context like any literal; with no constraining context an
integer defaults to `i64` and a float to `f64` (a visible default — it affects overflow width /
precision). A *value* literal that provably does not fit its context type (`x: u8 := 300`, an
argument / field / array element / return value) is a **compile error**, not a silent wrap — cast
explicitly (`0xFFFFFFFF as i32`) if the wrapped bit pattern is wanted; `-128` is checked at its
effective value so it is a valid `i8`. Runtime arithmetic overflow still wraps, and an over-wide
`match` *pattern* literal still truncates to the scrutinee's type by the defined wrap rule.
(`draft.md` §4 "Integer Literals".)

### Statement termination and line continuation

A newline terminates a statement; braces delimit blocks and indentation is insignificant. `;` is an
**optional separator** used only to put several statements on one line, so any block can be inlined.
A line that **begins** with `.` (the pipeline form) or a binary operator continues the previous line,
which is how a multi-line chain is written without any continuation marker.
(`draft.md` §4 "Statement Terminator".)

### Numeric conversion

No implicit coercion — not even widening. The explicit `as` operator is the **only** conversion,
between the numeric primitives (`i8..u64`, `f32`/`f64`) and `char`:

```align
b: i64 := a as i64        // widen (explicit); int→int truncates/extends with defined wrap
n := x as i32             // float → int truncates toward zero, saturating (no UB; NaN → 0)
code := 'A' as i32        // char ↔ int = the Unicode code point; char never pairs with a float
```

`bool` and composite types do not participate. Integer overflow is defined two's-complement wrap;
explicit `checked_*` / `saturating_*` / `wrapping_*` ops cover the rest. Division by zero is never
silent — a runtime `/`/`%` by zero aborts, a constant one is a compile error — but `INT_MIN / -1`
wraps to `INT_MIN` (`INT_MIN % -1` yields `0`), consistent with the two's-complement overflow rule;
only zero divisors abort. Unary `-` is signed, so negating an unsigned type (`x: u32 := -5`) is a
compile error, not a silent wrap — cast explicitly if the wrapped pattern is wanted.
(`draft.md` §4 "Numeric Conversion".)

### Bitwise & shift

Integers have `&` `|` `^` `~` and the shifts `<<` / `>>` (integer-only — `bool` uses `&&`/`||`/`!`;
no implicit coercion, so the shift amount shares the value's type). Precedence is Go's: `<< >> &`
bind like `*`, `| ^` like `+`, so all of them bind tighter than comparison (`a & b == c` is
`(a & b) == c`). A shift amount is masked mod the bit width (defined, zero-cost); `>>` is arithmetic
on a signed value, logical on an unsigned one. The same operations apply lane-wise to integer
vectors, with scalar broadcast in either binary operand (see SIMD below). The `bitset` type is built on these. The logical
`&&` / `||` **short-circuit** (the right operand runs only when the left doesn't decide the result),
so a guard like `i < xs.len() && xs[i] > 0` never indexes out of range; the bitwise `& | ` always
evaluate both operands. (`draft.md` §4 "Bitwise and Shift Operators".)

### Constants

A top-level `:=` (outside any function) is a **named constant**: the same keyword-less binding form,
evaluated at compile time and substituted as a literal at each use. It is immutable (no `mut`); its
value is a scalar / string built from literals, unary/binary operators, and other constants.

```align
WIDTH: i32 := 6
AREA := WIDTH * 7        // folded at compile time
GREETING := "hello"
```

A constant's type is fixed at the definition (it does not infer from a use site — it is stable
across modules), so an unannotated integer defaults to `i64` / a float to `f64`; annotate otherwise.
`pub` exports it; an importer names it qualified (`mod.NAME`), like a `pub` function/type.
(`draft.md` §4 "Constants".)

The one non-literal leaf admitted specially is the exact zero-argument native-null constructor:

```align
pub NULL: raw := raw.null()
```

It folds to an immutable target null pointer with no allocation, runtime initializer, or constructor
call. Other calls, `unsafe` blocks, raw operations, and non-null pointer expressions remain rejected
in constants. A normal expression-level `raw.null()` still requires `unsafe`; reading the folded
constant does not. Raw null remains outside the aggregate-constant element domain, whether written
directly or through another constant. This does not add a second absence model: ordinary absence
remains `Option<T>`.

An initializer may be an **array literal** — an aggregate constant, typed **`slice<T>` not `array<T>`**
(ownership is a property of the type, so a top-level constant owns nothing; like a `str` literal, it
is a `{ptr,len}` view of a per-unit read-only table, shared and never copied):

```align
PRIMES := [2, 3, 5, 7]          // slice<i64> (inferred)
SCALE: slice<f64> := [0.5, 1.0] // annotated element type
DAYS := ["Mon", "Tue"]          // slice<str>
```

Elements are scalars / `str` sharing one type (inferred or from the `slice<T>` annotation), each
folded like a scalar constant. A constant index folds to the element (`PRIMES[1]` is `3`, no load); a
dynamic index / `.len()` / slice / pipeline reads the table with no allocation. An `array<T>`
annotation is rejected. Deferred in an element: function calls, `as` casts, nested arrays, references
to other aggregate constants, and struct constants / elements.

A constant table is **read-only**. It views the per-unit read-only data section, so writing through
it — `TABLE[i] = v`, or passing it to an `out slice<T>` parameter — is a compile error *even through
a `mut` binding or a sub-slice* (a `mut` binding rebinds the view, it does not make the storage
writable). The same rule covers a string literal's byte view (`"…".bytes()`); copy into an owned
array to modify. A `pub` constant's value is part of the exported interface (the initializer ships
and re-folds in importers), so a `pub` constant's initializer may reference only `pub` constants.
An initializer may use an imported module's `pub` scalar, `str`, or raw-null constant as
`module.NAME`; the import is required, and its definition-fixed type is preserved. Private and
missing references, import cycles, and aggregate-constant aliases reject.
Division by zero, a cyclic definition, and a type mismatch in a constant are compile errors.

Function completion matches the declared return. Unit functions may use bare `return` or reachable
fallthrough. A non-Unit function must produce its value on every reachable path through a typed
tail expression or `return value`; bare `return` and reachable fallthrough are compile errors.
A proven non-fallthrough path needs no value.

### Type declarations (keyword-less)

```text
User  { id: i64, name: str }              // struct (field: Type bodies)
Shape { Circle(f32), Rect(f32, f32) }     // sum type (variant bodies)
```

Record initializer expressions evaluate once, in written order, capturing each value before
evaluating the next initializer. Field layout and JSON output retain declaration order.
A later initializer cannot read an owner consumed by an earlier initializer.

A sum type models variation (there is no class / inheritance). Construct with `Type.Variant`
(`Shape.Circle(3.0)`); branch with an exhaustive `match` expression (every variant covered or a
`_` wildcard — a missing variant is a compile error). Several variants share one arm with an
**or-pattern** `A | B` (bare variant names, binds nothing). `match` also supports integer and `char`
values, inclusive ranges (`min..=max`), exact string literals, and literal or-patterns
(`1 | 2 | 5..=10`, `"get" | "head"`). Non-exhaustive integer matches and every `char`, `str`, or
`string` match require `_`. String patterns have no ranges; they compare decoded UTF-8 bytes exactly
and borrow the once-evaluated scrutinee without cloning, allocation, or moving an owned string.
`Option<T>` / `Result<T,E>` are sum
types; `match` works on them, with `else`-unwrap and `?` as the common-case shorthands.

When the scrutinee is a stable place whose complete root/path pair has a direct shared or exclusive
borrow fact — the borrowed parameter itself or a checked struct-field path below it — `match` reads
the tag and active payload in place. A descendant field fact does not promote an owning parent or a
mixed-provenance local. Borrowed mode admits Copy scalars/views (including `resource_ref<R>`), `string`, `buffer`, `writer`, `command`, ordinary dynamic scalar
and AoS record arrays, and finite acyclic structs and tagged values built recursively from those
forms; array elements obey the same closed grammar. Fixed and specialized arrays, tuples, other
collections, owned resources, other opaque handles, and other unsupported Move shapes retain the borrowed-place
diagnostic. An admitted non-Copy payload binding is a caller-owned read-only projection: it keeps the payload's static type
for field and method checking, but has no independent `Drop` or cleanup bit, does not move or null
the source, and does not trigger a hidden aggregate copy. Copy fields remain readable, owned
`string` fields can use the existing non-consuming conversion to `str`, and that owned string leaf
may use the existing `.clone()` operation for an explicit owned copy. A borrowed arm binding is not
a stable place for a nested borrowed `match`; that use is rejected and never falls back to consuming
extraction from the outer source. Returning, storing, capturing, sending, or consuming the whole
non-Copy/Move
payload is rejected by the ordinary borrowed-place diagnostics; existing Copy/view matching retains
its current result behavior. Views derived from an admitted payload follow the existing inferred
owner-generation and region rules. A free-standing or otherwise owning scrutinee retains the
existing consuming match behavior.

R82 shared-carrier completion is implemented in the consolidated R77–R83
provider branch. [Plan 56](impl/56-r77-r83-composition-plan.md) adds only
`process.user_namespace` to the existing recursively admitted borrowed-payload
grammar. Stable optional and record-contained shared matches retain the source
owner; the existing explicit `inherit_namespace` call owns its native duplicate.
No owner extraction, exclusive indexed borrow, new handle family or native
operation is added.

Stable `buffer` and `writer` fields, including nested fields and checked borrowed
match projections, support their existing non-consuming receivers: buffer
`.bytes()`/`.len()`/`.capacity()` and writer `.write(...)`/`.flush()`. The original owner keeps
the handle and its only cleanup; byte views retain that owner’s generation and
lifetime. Plain field assignment still moves, and exclusive partial-Move-field
arguments remain excluded. [Request 61’s contract](impl/37-borrowed-buffer-writer-plan.md) owns receiver validation and closure.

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
[settled disposition](open-questions.md#borrow-safe-sum-and-dynamic-aggregate-projection--settled-2026-08-18-extended-2026-08-19-and-2026-08-31)
records the rationale and reopening condition.


Ordinary indexing of an admitted `array<str>` or AoS array of Copy records with any admitted
region-bearing Copy field, including direct or nested `str` and `slice<T>` fields,
preserves the complete owner generation and input/arena roots for direct, field, and
borrowed-projection bases. Return and `borrow mut` retention cannot outlive those roots. A
terminating index forms no bounds action or result.

Indexing an `array<string>`, `[string; N]`, or `slice<string>` yields a non-consuming `str` view. The array remains the sole owner;
the view carries its complete source generation and contained region roots and creates no clone,
allocation, cleanup bit, nulling, or transfer. Receiver/index order, termination, and hard bounds
behavior match every ordinary dynamic-array index. Other whole Move elements are not ordinary
values.

An indexed Move element of an admitted ordinary fixed/dynamic array or slice may be passed only
to an explicit shared-`borrow` parameter selected by a direct, imported, or function-value call.
Whole fixed elements accept constant or runtime indices under plan165. A source-formed fixed
`StructArray` indexed Move field still requires an integer-literal index, such as
`inspect(rows[0].field)`. The array
base must be a stable local, borrowed/projection binding, or struct-field path. Its complete root is
reserved from once-only index evaluation through every later argument and the call action; any
possibly overlapping move, Drop, replacement, transfer, or mutable borrow is rejected. MIR emits
the existing bounds check at the indexed argument's source position only after the index falls
through, retains no pointer while later arguments evaluate, and forms the pointer only after every
later argument falls through and the root is revalidated. A terminating index forms no guard,
descriptor, later argument, pointer, or call; a terminating later argument forms no pointer or
call. The element stays
caller-owned, and a returned or mutably retained view remains rooted in the array generation and
contained region roots. By-value Move-element indexing, temporary or nested-index bases, and
element `borrow mut` remain rejected.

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

```align
area := match s {
  Circle(r)  => 3.14159 * r * r,
  Rect(w, h) => w * h,
}
```

### Loop

`loop { ... }` is the one sequential-control construct, and an expression: `break expr` ends the
loop with that value (bare `break` = `()`); all breaks in one loop unify like `match` arms; a
`loop` with no `break` diverges. There is no `for`, no `while`, no `continue`, no labeled break.
`?`/`return` exit the function; `break` is the only loop exit and cannot cross a lambda boundary. A
`break` value obeys the return-escape rule, so it may not borrow a per-iteration local (`.clone()`
to carry one out); a `break` lexically inside an `arena {}` / `task_group {}` **nested in the loop**
is rejected today — restructure so the region ends before the `break`.
Pipelines are the collection-traversal idiom; `loop` serves sequential control (EOF pumps, retry,
convergence). An index-walk warning is planned but not implemented. Recursion stays legal for recursive problems
(parsers, trees) but is not iteration: no tail-call optimization is guaranteed. See `draft.md` §4
"Loop".

### Display, literals, equality, shadowing, floats (2026-07-09)

`print(x)` takes primitives only, with a stable per-type display contract (floats = shortest
round-trip; `bool` = `true`/`false`; strings verbatim); printing an aggregate is a compile error.
String literals are single-line; escapes are `\n \t \r \0 \\ \" \' \u{...}` and an unknown escape
is a compile error; a `char` literal holds one Unicode scalar. `==` is scalars + strings only —
no structural equality (explicit fields / `match` / pipeline instead). No shadowing: a name binds
once per scope chain — with one exception, two **disjoint sibling blocks** may each bind the same
name, because neither is in the other's chain. Floats are IEEE 754 and never abort (`x/0.0` → `±inf`, NaN ≠ NaN); only
integer division aborts. `str`/`string` are `Ord` (byte-lexicographic; locale collation is a
library concern), so strings sort and compare. A `sort_by_key` key is an `Ord` value: a number,
`char`, borrowed `str`, or owned `string`. Keys are evaluated once in surviving input order and
retained until comparisons finish. The ordinary returned cleanup bit controls ownership;
independently owned string bytes are dropped exactly once after sorting. Comparison scratch holds borrowed headers, without an implicit byte clone; the explicit
materializing terminal adds one transient owner-header column for string keys (plan 134).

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

`else` works on `Result` as
well as `Option` — the intent triangle is `?` propagates / `else` falls back / `match` inspects.
Details: `draft.md` §4 (display, equality, ordering, floats) and §12 (literals and escapes).

Float arithmetic is ordered and uncontracted by default. The block expressions
`float(reassoc) { ... }`, `float(contract) { ... }`, and
`float(reassoc, contract) { ... }` explicitly permit f32/f64 reassociation and/or multiply-add
contraction for arithmetic written lexically inside them, including array-pipeline `sum`/`dot` and
fixed-vector `sum`/`sum_where`/`dot` products and accumulation. Nested scopes union permissions within one function body. Every named, inline,
lifted, or escaping function body starts strict; a lambda needs its own visible inner scope for
relaxed arithmetic, and no call site adds flags to callee operations. Scopes grant per-operation permission, not
optimization isolation for reassociation: independently permitted operations may combine after
inlining, while a strict participant blocks the rewrite. Contraction is selected before LLVM only
for a direct multiply/add-subtract pair whose two operations both carry `contract`; no raw LLVM
`contract` flag is emitted, so later inlining cannot absorb a strict multiply. Relaxed NaN and infinity inputs remain defined; only the named
rounding, association, signed-zero, and NaN-payload variation is permitted. There is no `nnan`,
`ninf`, `nsz`, reciprocal, approximate-function, bundled fast mode, or ambient compiler switch.
The scope otherwise behaves as a plain value-producing block. See plan 77 for the complete record.

Comparison operators and `Eq`/`Ord` bounds accept both `str` and owned `string`. An owned operand
is compared through a non-consuming, zero-cost `str` borrow, including in mixed `string`/`str`
comparisons and monomorphized generic functions.

### Generics

A function may declare type parameters — `fn f<T>(...)` — and is **monomorphized** per distinct
concrete instantiation (zero run-time cost; a Move `T` moves, a Copy `T` copies). Type arguments
are **inferred** (from arguments or the expected type via the binding annotation) — no turbofish.
A bare type parameter is **opaque**: passed / returned / stored by value, with no operations of its
own (`x + x` on a bare `T` is rejected). A **builtin bound** grants capabilities — `fn f<T: Bound>`
— in a fixed `Num ⊃ Ord ⊃ Eq` hierarchy: `Num` = arithmetic+ordering+equality (numbers), `Ord` =
ordering+equality (numbers, `char`, `str`), `Eq` = equality (numbers, `char`, `bool`, `str`). A type
argument that does not satisfy the bound is a compile error. No user-defined trait bounds.
`RegionPlain` and `SoaPlain` are separate closed structural bounds outside the numeric hierarchy.
`RegionPlain` grants region-backed plain construction. `SoaPlain` accepts exactly a nonempty struct
of integer/float/`bool`/`char`/`str` fields and grants only symbolic `soa<T>` formation at a generic
boundary. Neither grants arithmetic/equality operations.

A type parameter may also appear nested in an `Option<T>` / `Result<T, E>` (parameter or return
position) — generic combinators like `fn unwrap_or<T>(o: Option<T>, d: T) -> T`. **Structs and sum types may
be generic** — `Pair<T> { a: T, b: T }`, `Opt<T> { Some(T), None }` — monomorphized per
instantiation, type arguments inferred from a struct literal's fields / a variant's payload
(`Pair { a: 1, b: 2 }`, `Opt.Some(7)`) or written as a type (`Pair<i32>`). In a generic function,
parameters may also occur under `array`, `slice`, and applications of top-level generic
struct/sum/resource definitions. These symbolic applications are fully substituted before
Move/escape analysis and MIR. `RegionPlain` is a closed builtin structural bound for region-backed
plain construction; it is not a user trait. Definitions nested inside functions, call-site
turbofish, runtime dictionaries/reflection, and new concrete container element capabilities remain
absent.

`soa<R>` is an additional symbolic template form only when `R: SoaPlain`. A public template
interface preserves that canonical symbolic application and bound for separate compilation. Each
instantiation substitutes the ordinary concrete `soa<Struct>` before Move/escape analysis and
emitted HIR/MIR. No abstract SoA or runtime type test survives monomorphization.

```align
fn id<T>(x: T) -> T = x                  // unconstrained: pass/return only
fn max<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }
fn unwrap_or<T>(o: Option<T>, d: T) -> T = o else d
n := id(5)        // T inferred from the argument; one specialized instance per type argument
```

A **no-payload generic variant has nothing to infer its type argument from** — `Opt.None` needs a
payload-bearing sibling to fix the type at construction.

A function-local `[]` has no element type of its own. It is accepted only when an enclosing
`slice<T>` context supplies the exact `T` (for example, a typed parameter or binding), and then
uses the normal zero-length fixed-array-to-slice borrow with no allocation. An uncontextualized
empty literal is a compile error.

### Memory

```text
value types
arena
explicit heap
unsafe
```

Escape lifetime and cleanup provenance are separate inferred facts. A value-carrying block keeps
its trailing value's region; `if` and `match` take the shortest continuing-arm region;
`else`-unwrap takes the shorter of the payload and fallback; `?` keeps the `Ok` payload region; a
`loop`'s value must satisfy the return-escape rule on every accepted `break`.
For an owned value, the same selected edge forwards a path-local bit that distinguishes individual
heap ownership from arena ownership. Moves clear the source; scope exit drops only a live
individually owned value. A `mut` binding may therefore change allocation region when every assigned
value outlives its scope, without leaking heap storage or individually freeing arena storage.

For a borrowed-place `match`, the exact stable root/path pair must have a direct shared or exclusive
borrow fact; a descendant field fact does not promote an owning parent or mixed-provenance local.
An admitted non-Copy/Move payload is a read-only projection with the source's owner generation and
no independent cleanup bit; the source is neither copied nor nulled. Admitted payloads are Copy
scalars/views (including `resource_ref<R>`), `string`, ordinary dynamic scalar/AoS-record arrays, and finite acyclic structs and
tagged values built recursively from those forms; array elements follow the same closed grammar.
Fixed and specialized arrays, tuples, other collections, owned resources, opaque handles, and other
unsupported Move shapes retain the borrowed-place diagnostic. Derived views follow the ordinary
borrow summary and region checks, while existing Copy/view matching retains its current result behavior. An owning-place
`match` keeps the consuming extraction and source-clearing rule.

An admitted projected `array<str>` element or view-bearing field of an AoS Copy record preserves
the source generation and every contained region through ordinary indexing, return, and mutable
destination retention. A terminating index forms no bounds action or result.

An indexed Move element is a stable call place only for an explicit shared-`borrow` parameter on a
direct, imported, or function-value target and a stable ordinary fixed/dynamic-array or admitted
slice base. Whole fixed elements accept runtime indices; a fixed `StructArray` indexed Move field
still requires an integer-literal index. The base root
cannot be invalidated during once-only index evaluation, any later argument, or the call action.
MIR checks bounds at the indexed argument position after index fallthrough, revalidates the root
after later arguments, and forms the pointer only at the call. A terminating index forms none of
those actions. The element remains caller-owned, and returned or mutably
retained views retain the array's generation and contained region roots. By-value and mutable
element forms remain unsupported.

A consuming `if` result can move a bound owned local from either arm. Only the selected
source is cleared; later use after a possible move is rejected. Replacement captures the
new value and clears its selected source before dropping the still-live old destination,
preserving conditional and direct self-assignment. Borrowed results retain their sources.

A Move argument passed by value transfers ownership to the callee, which becomes responsible for
its drop. Only free-standing owned values may cross a call boundary. Arena-owned values must stay
in the caller's arena and be passed through a non-owning slice/view. The restriction is recursive
for owned aggregates. Argument evaluation remains caller-owned until the call is reached, so an
early exit while evaluating a later argument cleans up every earlier owned component. Synthesized
calls follow the same rule: `Result.map_err` cannot pass an arena-owned Move error to its mapper,
and a pipeline function cannot receive or produce a Move element without per-iteration cleanup.
Project or produce a Copy or borrowed value instead. `reduce` and materializing `scan` require a
Copy accumulator until per-iteration transfer and error cleanup are explicit. A mapped result
preserves the selected `Ok`/`Err` allocation bit and cannot outlive either its source or mapper
captures. A Move value leaving a `task_group` carries the trailing local's ownership bit and clears
that inner source before an outer return or call takes ownership.

An aggregate has one path-local cleanup bit, so its owned members must all be free-standing or all
be arena-owned. Mixing allocation modes in one tuple, struct, sum value, or owned array is rejected.
Replacing an owned field or element must preserve the existing mode. A stable writable record field
path supports same-type replacement for every already-admitted owning field with a complete Drop
plan, including owned arrays and nested Move records. Evaluate and retain the RHS, clear its
selected moved sources, drop the old live destination once, then store the replacement. Siblings
and the enclosing owner's lifetime remain intact, with no implicit clone or allocation. This does
not admit new field types or widen indexed array-element-field replacement. A bare
`array<string>` is a valid ordinary struct field with element-wise Drop, but remains outside the
shipped borrowed JSON schema. The accepted direct-owned JSON route below admits it only in that
route's closed flat record. A finite Move struct containing that field retains the existing
Option/Result/user-sum payload behavior and active-tag Drop. Use `array<str>` when the strings are
borrowed. Borrowed members do not
participate in this allocation-mode check. A path-dependent one-owner aggregate forwards its
runtime mode, but mutation requires a definite mode. After generic substitution, a struct field may
be Copy or recursively Move when its finite, non-recursive Drop plan is known; this does not make an
otherwise unsupported container element legal.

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

`Option`, `Result`, and user sum payloads recursively accept finite non-recursive types with a
known Drop plan. A tagged value is Move when any possible live payload is Move; Drop follows the
active tag, while construction and owning-place extraction move the payload and clear its old owner.
An admitted borrowed-place `match` reads the active payload in place and leaves the source owner
unchanged. Structured
owned errors and `Result<Option<MoveOutput>, MoveError>` therefore use the one existing error and
ownership models. Arbitrary collections of Move elements remain a separate container capability.

Function parameters may instead be `borrow x: T`; a shared borrow accepts a stable bound Copy or
Move place, does not consume its owner, avoids a by-value aggregate copy, and may return an inferred
view of the current generation. It does not make a temporary addressable. `borrow mut x: T` accepts
a writable Move or Copy place and is exclusive for the call. An owned replacement ends the
displaced generation. A proven Copy-view descriptor rebind or element write preserves its
addressed allocation: an older alias keeps its captured header and observes shared backing
updates, with old element-owner dependencies retained unless a complete whole-element
overwrite is proved.
Unknown effects remain conservative. A returned view follows the post-call destination fact.
Copy mutable borrow is the in-place state-update form.
Parameter modes and inferred return-borrow summaries cross module interfaces; function-value types
also retain every mode, both return-borrow/region summaries, and the Move-return cleanup ABI, so
indirect and direct calls use the same ABI and result lifetime. Named summaries record parameter
roots; concrete closure targets additionally record capture slots resolved through the selected
environment. Function-value joins preserve target-relative capture roots and union compatible
parameter roots; an
unresolved higher-order parameter uses every compatible input, including embedded borrow/region
provenance in a by-value Move value. That provenance transfers with a returned Move result; a bare
view of an owner destroyed inside the callee remains illegal. Lifetimes are never written.
Mutation rooted only in an explicit `borrow mut` parameter remains Pure when the body has no other
Impure operation; alias checking proves the input exclusive. Captured mutation, unsafe/FFI, I/O,
and database work remain Impure.

Call-site exclusivity checks every peer mode beside `borrow mut owner`: `ByValue`, `Borrow`,
`BorrowMut`, and `Out`. Direct overlap or a recursively carried view, resource reference,
dependent-resource parent, or aggregate provenance rooted in the owner's previous generation is
rejected, including distinct holder aggregates. Generation invalidation therefore never delivers a
dangling peer argument to the callee. The rule is structural, not package-named. Replacing an owned
pointee through `borrow mut` drops the old value before the store and updates the caller's cleanup
bit; an unchanged pointee receives no callee function-exit Drop.

Shared/exclusive calls may use stable sibling record fields when both their paths and addressed
backing are proved disjoint. A shared root alone does not imply aliasing; different field names
alone do not prove independent backing. Same-field, ancestor/descendant and unknown-backing
conflicts still reject. Updating a field preserves observations of proved independent sibling
storage. Plan 65 owns the detailed access contract.

Value parameters, captures and ordinary function results carry read-only
`slice<T>`/SoA view leaves, recursively through aggregates and collections.
Top-level `borrow mut` and `out` view parameters require writable backing and
authorize element writes; embedded views remain read-only. Owning values retain
authority over owned storage. A read-only outer view restricts every projection,
including access to an owned element. Authority belongs to the descriptor, so a
returned alias does not restrict the caller's original writable alias.

A mutable view argument retains its authority only when its descriptor is proved
unchanged. A possible rebind makes it read-only on return; element writes alone
do not. Ordinary returned views are always read-only. Validated text/codec readers
must be valid at every return or mutable-output publication, including early and
`Err` exits. Later writes invalidate them; a fresh validation never revives an old
reader. Direct, indirect, callback and imported calls use this same boundary.
No allocation, implicit copy or runtime permission check is added (plan 240).

`array<T>.truncate(new_len: i64) -> ()` shortens an exclusively accessible dynamic array in place.
It accepts stable mutable locals and admitted exclusive array/record-field places. The count must
be in `0..=old_len`; invalid counts abort before Drop or mutation. Removed owned elements are
dropped once in ascending index order, then the new length is published. The retained prefix,
pointer and outer allocation remain, even at length zero; there is no allocation or copying.
No overlapping view or indexed borrow may survive the action, even for a no-op count. Fixed arrays,
slices and SoA are excluded. This avoids the new owner and copy of `xs[..n].to_array()`.
(`draft.md` §7; plan 66.)

Every recursively Move return carries one dynamic path-selected cleanup bit through direct,
indirect, and imported ABIs. The caller stores it beside the result. Return borrow/region summaries
describe provenance and never reconstruct this ownership bit.

`borrow`, `out`, and `resource` are contextual words. `borrow name: T`, `borrow mut name: T`, and
`out name: T` select parameter modes; `borrow: T` and `out: region` use ordinary parameter names.
`resource Name = path` is recognized only at item position, leaving `resource.from_raw` and
`resource.borrow` parseable as dotted intrinsic calls.

`arena name {}` binds a scope-local `region` capability. Ordinary functions may accept that value to
allocate into the exact caller-selected arena; returned arena values remain tied to the lexical
block. The capability is Copy but cannot escape, enter aggregates or FFI, be captured by or
otherwise sent to any parallel worker (`spawn` or `par_map`), or be constructed by users. A
function value is Send only when every capture environment reachable through its concrete callable
targets is Send; moves, joins, nested closures, and helpers cannot conceal a region. Missing target
or environment provenance fails closed, while a noncapturing named or lifted function has an empty
environment. This non-Send rule is independent of inferred purity; sequential closures and
pipelines may capture a region when the ordinary lexical region rule permits it. Anonymous `arena {}` is the same mechanism
without a bound capability.

### Error handling

```text
Result<T,E>
?
Error { NotFound, Invalid, Denied, Timeout, Code(i32) }   // canonical builtin error sum type
```

No exceptions. `E` is any sum type **or scalar** (a domain may use its own error enum). `Error` is the builtin
error type — construct `Error.NotFound` / `Error.Code(c)`, use `error(c)` as syntax sugar for the
explicit builtin `core.Error.Code(c)`, `match` it, and at
`main` it maps to the process exit code. Fallible builtins (`fs.read_file`, `json.decode`, …)
return `Result<T, Error>`. A fallible `main` (`fn main() -> Result<(), E>`) restricts `E` to the
builtin `Error` (the only type with a defined exit-code mapping; a user error enum there is a
compile error — convert with `map_err(to_error)?`). `?` requires the same `E` (no implicit conversion — convert explicitly
with `result.map_err(f)`). Error **context is structured, not free-form**: a variant carries the
relevant data (a position, a code), e.g. `ParseError { BadToken(Pos), Eof }` — there is no
`.with_context("…")` string-chaining.

The compiler-provided nominal aliases are exactly `Error` → `core.Error`; `argon2_params`,
`rs256_private_key`, `rs256_public_key`, `es256_private_key`, `es256_public_key`,
`ed25519_private_key`, and `ed25519_public_key` → the same name prefixed by `crypto.`; and
`regex_match` → `regex.regex_match`. `core.Error` is language-syntactic core and is always available
without an import. The crypto and regex explicit spellings require respectively `import std.crypto`
and `import std.regex`, and their type references count as uses for the unused-import lint. A
non-entry module may declare a local type with any of those bare names: bare lookup resolves locally,
the explicit spelling still names the builtin, and importers use the ordinary qualified local name
such as `pkg.db.Error`. Without a same-module declaration the bare alias retains its builtin meaning.
The entry module cannot declare a type whose unmangled canonical name collides with one of these
builtins.

The entry signature is exact. No-argument `main` returns only `()`, exact `i32`, or
`Result<(), Error>`; `main(args: array<str>)` returns exactly `Result<(), Error>`. Unit and Result
forms use an i32-returning C wrapper; exact i32 is the C entry directly. Every other parameter or
return shape is a compile error. Native arguments, including the program name, must be valid
UTF-8 before an argv main starts or its header array is allocated. Empty arguments are valid
and accepted bytes are unchanged. Invalid text reports `Error.Invalid` (`error: code 2` on
stderr) and exits 2 without running the Align body. Only the header array is owned; text
borrows process-lifetime argv bytes. No-argument main forms do not inspect argv.

### Data processing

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
zip
```

`zip(a, b, ...)` is the same-index multi-source pipeline source over two or more arrays/slices of
Copy primitive scalars (`zip(a, b).map(fn v { v.0 * v.1 }).sum()`). Every runtime length is checked
equal before the loop and fixed unequal lengths are a compile error; the per-index tuple is an SSA
value, never an allocated tuple array. For `map_into`, `dst` must be disjoint from every source,
while the sources may alias each other.

`group_by(.key).sum(.value)` yields **two parallel arrays** — the distinct keys and their per-key
aggregate — not a hash map. First cut: an `i64` or `str` key over a `soa`, or a `str` key over an
`array<Struct>`, with an `i64` value and `sum`/`min`/`max`/`count`.

A bound `soa<R>` also supports `rows.group_by(.key).agg(sum(.v), min(.v), max(.v), count())`.
It groups once per row and updates the requested aggregates in argument order.
The first owned column holds the distinct `str` or `i64` keys. Each following
owned `array<i64>` holds the corresponding aggregate. String key bytes borrow
the source and groups appear in first-occurrence order. Integer key order is
unspecified. Empty input produces empty columns. Sums wrap on overflow.

### Reduction

```text
sum
min
max
count
any
all
dot
```

`min`/`max` is one operation with one lowering in every spelling — the pipeline terminal `xs.max()`,
the scalar method `a.max(b)` and the vector lane reduction `v.max()`. On floats it is IEEE 754-2019
`minimum`/`maximum`: **NaN propagates** and the signed zeros are ordered (`max(-0.0, +0.0)` is
`+0.0`), identically on every target; on integers it is the element type's signed or unsigned
minimum/maximum. An empty pipeline yields the fold identity (the type's extreme, `∓inf` for a
float). A hand-written `if xs[i] > best` loop is a different program — an ordered comparison skips
NaN and carries no minimum/maximum semantics — so it is not the vectorizable spelling.
(`draft.md` §8.)

Stages and reducers take a named function or an inline lambda `fn x { ... }` (parameter types
inferred). An inline pipeline lambda passes captured Copy values as extra arguments, without
an allocated closure environment. `where(.active)` is shorthand for a one-field lambda.
Stored or passed capturing function values instead use a frame-local environment; they cannot
outlive it or their borrowed captures. Returning function values remains unsupported, and an
enclosing arena does not extend a closure environment's lifetime. A literal consumed by `spawn`
uses fresh task-group storage and admits the owned inputs described under Concurrency.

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

Pipeline operands are evaluated in written order: receiver/source, each stage and its one-time
Copy-capture snapshot, then terminal arguments and their captures. In `reduce(init, fn ...)` and
`scan(init, fn ...)`, stage captures are snapshotted before `init`, while reducer captures are
snapshotted after `init`. The loop reuses those snapshots rather than reloading enclosing locals.
An intervening argument may not invalidate the owner of a captured view. A non-continuing operand
suppresses every later snapshot and callback. Copy is not by itself worker-sendability: a
`par_map` range rejects `region` in every staged and terminal capture, recursively including
function-value environments, independently of effect, while sequential pipelines keep the
ordinary lexical-region rule.

Sequential `map` / `where` / `reduce` / `scan` / `partition` / `any` / `all` callables may be
Impure. They run in input-index and stage order, exactly once for each element that reaches them; a
false `where` suppresses every later stage and reducer for that element. `any` / `all` do not
short-circuit; an implementation may stop at the deciding element only where no call can be observed. Effects restrict optimization legality, while explicit `par_map` still requires
Pure callables and transitively worker-Send captures; `region` is rejected even when the callable
is Pure or only a nested callable environment reaches it. Pure
alone does not make a trapping or nonterminating call safe to speculate.
`sort` and `sort_by_key` are stable. A `sort_by_key` key callable may be Impure; it runs exactly once
for each surviving element, in input-index order, before any reordering, and sorting never calls it
again.

`sort_by(cmp)` permits sequential Impure comparisons and is stable for a strict
weak order; a terminating inconsistent comparator still preserves the input
permutation. After collection it performs left-to-right insertion runs of at most
32 elements (`cmp(current, predecessor)`, scanning right to left), then bottom-up
merges of widths 32, 64, and so on (`cmp(right_head, left_head)`, false selects
left). Empty/singleton inputs and tail drains make no calls. No adaptive probes
are allowed. The exact observable procedure is specified in `draft.md` §8 and
plan208. Only where no call can be observed may another one stand in, with the same
result for every strict weak order: `sort()` where the comparator is `<` or `>` of the two elements.
There are no key columns; merge scratch is allocated only after insertion for more than 32 elements.

A pipeline **materializes** either into a fresh owned `array<T>` (`.to_array()`) or into a
caller-provided `out`/`mut` slice (`.map_into(dst)` — the caller-storage counterpart). `map_into` is
length-preserving (`map` / field-projection stages; `dst.len() == src.len()`, a mismatch aborts) and
yields `()`; because the compiler proves `dst` is a distinct buffer from the source (the `out`
no-alias rule), it emits the disjoint-buffer `noalias` without a runtime overlap check.
Vectorization still depends on the operations, target and profile.
An `out` parameter (`fn scale(src: slice<T>, out dst: slice<T>)`) is a writable output
buffer that must not alias any other argument — both a safety constraint and the no-alias hint.

SIMD is two layers: the pipeline (`map`/`where`/`reduce`) is the width-agnostic main road — it never
names a width, so bulk vectorization (including future scalable ISAs, SVE/RVV) is chosen in the
backend and stays a hardware detail. `vecN<T>` / `maskN<T>` (below) are the fixed-size escape hatch
for hand-written register kernels.

The register layer's surface: a vector is built from an array literal under a `vecN<T>` annotation;
elementwise `+ - * / %` and directly supported unary float math operate lane-wise.
Integer vectors also support lane-wise `&`, `|`, `^`, `<<`, `>>` and unary `~` for
all signed/unsigned 8/16/32/64-bit elements and all four vector widths. Binary
operands are equal vector types or one vector and its exact element scalar in
either order. Each shift count is masked modulo the element bit width, including
negative counts; signed right shift sign-extends, unsigned right shift zero-fills.
Masks and floats do not support this family; unary vector `-` and `!`, and
vector logical `&&` and `||`, remain unavailable. These operations are Pure Copy values and allocate nothing.

`round_even()` is a zero-argument method on `f32`, `f64` and their float vectors.
It returns the same type, rounding to the nearest integral floating value with
ties to the even integer. It preserves signed zero (including `-0.5 -> -0.0`),
infinities and integral finite values. NaN remains NaN; its payload, sign and
quieting are unspecified. It never aborts or allocates. `round()` continues to
round ties away from zero. Vector semantics apply independently to every lane.

The target, lane type and width determine whether an operation uses one or more
vector instructions or scalar instructions. `exp`, `exp2`, `log`, `log2`, and `log10` are zero-argument methods on `f32`, `f64`,
and the corresponding `vec2/4/8/16` types. They lower to matching LLVM intrinsics and vector
semantics are lane-wise, but LLVM may scalarize a vector intrinsic when the selected target has no
vector math provider. No ULP or scalar/vector/cross-target bit-identity guarantee applies; last
bits and NaN payloads may vary by LLVM, target library, vector width and target. The usual
zero/infinity/NaN result classes are defined and the functions never abort. Optimized IR shows the
exact pre-instruction-selection shape, and `explain-opt` accounts for eliminated or merged
operations, retained vector form, and scalarization at that stage. Eliminated-or-merged rows are
verbose-only. A retained operation without a provider warns that instruction selection may still
scalarize it; only emitted-object inspection establishes final machine SIMD. A
comparison yields a `maskN<T>`, which is a **nameable** type (annotation, parameter, return) with the
same element and width as the compared vectors; `select(m, a, b)` blends. At least one of `a` and `b` supplies the vector. The other may have the same vector type or its exact scalar element type. All three expressions evaluate once from left to right, and a scalar broadcasts with its exact bit representation. A mask **gates
structurally**: because a mask is one bool lane per lane and has no machine-level element type,
`select` and `sum_where` accept any mask with the same lane count and the same lane bit width as the
vectors it gates (`mask4<f32>` gates `vec4<i32>`/`vec4<u32>`/`vec4<f32>`; `mask2<f64>` gates the
64-bit family), which is what makes masked-index algorithms expressible with exact integer indices.
A differing lane count or lane width is rejected, and the mask *type* a comparison produces is
unchanged. A **scalar broadcasts on
either side** of a vector op (`v + 5`, `5 + v`), preserving operand order for the non-commutative
ops, and its type must unify with the element. A `slice<T>` bridges memory and registers:
`s.load(i) -> vecN<T>` reads `N` consecutive elements from runtime index `i` (width/element from the
target annotation) and `s.store(i, v)` writes them back into a **writable** (`mut`/`out`) slice; both
are bounds-checked and emitted at the *element* alignment, so only an `align(N)` binding promotes a
provably aligned offset to an aligned load. `v[i]` reads lane `i` and `v[i] = x` writes it, both at a
compile-time-constant index in `0..N`, the write requiring a `mut` vector local. (`draft.md` §9.)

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
compiler fallback. No `logp1` alias is provided. [Plan234](impl/234-cancellation-sensitive-math.md)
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
[Plan235](impl/235-trigonometric-math.md) owns exact native identities, combined-helper ABI and
inspection rules; `explain-opt` reports these operations using the existing
three-state visibility contract.

`array<T>` is row-major (array-of-structs); `soa<T>` is the explicit column-major (struct-of-arrays)
layout, so a field-wise pipeline reads contiguous values from the selected columns. A `mut` SoA
view supports scalar/`str` field stores and whole-row replacement. Stored `str` descriptors retain
their input lifetime; a shorter-lived view cannot be stored into longer-lived columns.
Build one with `.to_soa()` (transpose an `array<Struct>`) or decode JSON into one
(`s: soa<User> := json.decode(d)?` fills the columns directly, without an AoS intermediate or
transpose), both arena-allocated. `json.decode`'s field contract is strict and
exactly-once (a missing or duplicated declared field is an `Err`; undeclared keys are skipped),
whatever the order of the keys in the rows before. A struct field may itself be a
`Struct` — `decode` recurses into the nested object and `encode` renders it back (a nested record
round-trips; the strict contract recurses; clean nested `str` fields stay zero-copy views into the input; selected escaped strings materialize in the enclosing arena).
Every JSON string token, including ignored keys and values, follows the RFC 8259 escape grammar:
`\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r`, `\t`, and `\uXXXX`. Raw C0 bytes,
malformed escapes, lone or reversed surrogates, and invalid UTF-8 are decode errors. A clean selected
string borrows the input; an escaped selected string is decoded once into the caller arena. A
selected escaped string outside an arena is an error, while ignored escaped tokens are validated
without a proportional scratch buffer.
A natural-layout record or AoS record-array root with a transitive `string` selects the
recursive materializing graph. The graph admits fixed-width integers, f32/f64, bool,
str/string, nonempty natural-layout records, non-nested Options and dynamic arrays of
supported scalars or records. It is acyclic with at most 128 record/option/array levels;
other constructors and explicit layout/alignment remain excluded. Every string and
array spine is individually owned. Borrowed text retains input/explicit-arena lifetimes,
so only fully owned results are independent of both. The three JSON operations share
one graph, recursive cleanup and target-bound V4 descriptor; Plan193 owns the exact
mixed-graph contract and interface19 identity. No-owned-text routes stay unchanged.
A field may also be an `Option<T>` (payload scalar/`str`/nested struct): missing key or JSON `null`
→ `None`, type mismatch → `Err`, present → `Some`; `encode` omits a `None` field entirely, so
`decode(encode(x))` round-trips (a non-`Option` field still errors when missing). The same JSON field
contract also admits the current Decode schema's `Option<Move-struct>` nested-record shape. Ordinary
decode, encode, and scope Drop preserve that admitted shape; a known partial-error cleanup defect
after a later required sibling fails is a separate ownership request. The scanner-only Copy
restriction does not narrow ordinary JSON behavior. A field may also
be an owned `array<Struct>` (the `messages: array<Message>` shape) — decode fills an owned
array-of-structs in the field (freed by the struct's drop) and encode renders it back, so a full
OpenAI request/response round-trips. The element struct may itself be Move and is deep-dropped.
The shipped direct-owned route above adds a flat `array<string>` field. The accepted Request 13
extension adds nested owned record/option/array graphs under its closed V2 predicate; top-level AoS
selection remains on the existing route. `soa<T>` columns stay primitive/`str`.

An owning package resource may expose a borrowed `soa<T>` view over its exact-length column buffer;
that resource generation is then the lifetime root. `pkg.db.batch_soa<T: SoaPlain>` uses this form.
It does not create an owned `soa<T>` value or admit Move-fielded columns.

The settled completeness design (`draft.md` §18.1 "Union (Sum-Type) Mapping"): a JSON `oneOf` maps to a sum
type discriminated by pairwise-distinct **shape classes** (compile-checked; O(1) dispatch, encode
writes the live payload bare); schema-unknown JSON is read through the zero-copy arena-backed
`json.doc` view (no serde-style value tree, no map type) — `d := json.doc(s)?` in an `arena {}`, then
total Missing-propagating navigation `d.get(k)` / `d.at(i)` (always a `json.doc`), `d.kind()` → the
builtin `json.kind` sum type, leaf accessors `as_str` / `as_i64` / `as_f64` / `as_bool` → `Option`,
`d.len()` / `d.key(i)` (objects-as-ordered-data), and `d.elems() -> slice<json.doc>` (materialize a
level once, then index/`len`/recurse — reuses the slice machinery, no new array type),
and `d.keys() -> slice<str>` (ordered decoded Object keys, preserving duplicates
and paired with `elems()`; non-objects/Missing are empty). `keys()` requires an
explicit arena for its header array and escaped-key bytes; clean keys borrow
input. Slice and elements retain both doc/input/parse-arena and call-arena
lifetimes. Its work is O(member count + key bytes), indexing O(1), with existing
parse errors and terminal arena allocation failure. `json.scan`
streams typed rows as a pipeline source. The
core.json surface is exactly `decode`/`encode`/`encode_bounded`/`doc`/`scan` — `validate<T>`,
`token`, and `field_table<T>` are deleted. `encode_bounded` is shipped with the same typed encode
plan and an inclusive emitted-byte ceiling. See `draft.md` §9, §14, §18.1.

`xs[i]` reads a bounds-checked element. A half-open range `xs[start..end]` slices instead: a
borrowed sub-view of a `str` (→ `str`) or an array / slice (→ `slice<T>`) — same storage, no
allocation, region-tied to the source. Bounds may be omitted (`xs[a..]`, `xs[..b]`, `xs[..]`);
`0 <= start <= end <= len` is checked at runtime (a violation aborts). `..` is slicing-only — not a
first-class value (the language has no counting loops; sequential control is `loop`). See
`draft.md` §7.

### Strings

```text
str
string
bytes
buffer
builder
```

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

`str` carries `.len()` (byte length), `==`/`!=` (byte equality), the byte-oriented
predicates `.contains(n)` / `.starts_with(p)` / `.ends_with(s)` (all `bool`),
`.find(n)` / `.rfind(n)` → `Option<i64>` (the first / last byte index, the index
siblings of `contains`; pair with range slicing — `i := s.find("=") else …; s[..i]`),
`.eq_ignore_ascii_case(o)` → `bool` (ASCII-case-insensitive byte equality, for
headers/protocols), and the
ASCII-whitespace trims `.trim()` / `.trim_start()` / `.trim_end()` (each yields
a **borrowed sub-`str`**, no allocation). All take a `str` (an owned `string` is
auto-borrowed) and work on bytes — UTF-8 is the representation, but the scan is
byte-level (the SIMD-friendly default the spec mandates over a `chars()` walk); the
predicates are backed by `memchr`-class scans. The trim set is the WHATWG ASCII
whitespace (space, `\t`, `\n`, `\x0c`, `\r`; not vertical tab); Unicode-whitespace
trimming is deliberately package-level, out of core. A `str`/`string` is **always valid
UTF-8** (a type invariant): a range slice `s[a..b]` uses byte offsets and aborts if a bound
splits a scalar, so arbitrary-byte work goes through `s.bytes()` (→ `bytes`, no UTF-8 obligation).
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

`starts_with` and `ends_with` compare bounded bytes without forming an interior
string slice: an empty needle matches and a longer needle does not. They allocate
nothing and compare at most the needle's byte length; no particular libc call or
SIMD speedup is promised.

`str + str` is a **hard error** — `+` never concatenates (a hidden allocation, and a second way to
build a string); the one way is a `builder`. (`draft.md` §7/§12.)

`builder` is a nameable opaque Move type. Direct helper parameters may use
`borrow mut output: builder` to append through existing `write*` methods; the
caller supplies a mutable binding and retains the owner. Shared `borrow` is
read-only, including through scope tails and selected branches. A borrowed
builder cannot move, return, capture, or finish; exclusive replacement follows
ordinary Drop-before-store rules. By-value parameters/results transfer ownership.
Append copies input bytes without retaining a view; passing the handle allocates
nothing. Aggregate placement and function-value formation remain excluded.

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
[Plan210](impl/210-text-builder-byte-views.md) owns the complete contract.

**Binary decode / encode.** Packed binary is read from a `bytes` view and written into a growable
`buffer`, bounds-checked and **endian-explicit**: every multi-byte read/write names its byte order
with a `_le` / `_be` suffix (`h.u32_le(0)`, `out.put_u64_be(n)`), and only `u8` / `i8` carry no
suffix. The scalar set is `u8`, `i8`, `u16`/`i16`, `u32`/`i32`, `u64`/`i64`, `f32`, `f64`; a read is
`bytes.<scalar>(off)`, its dual `buffer.put_<scalar>(v)`, and `buffer.append(data)` copies a raw
`bytes`/`str` blob in. The value handed to `put_*` must match the writer's scalar type **exactly**
(no silent coercion), and an out-of-range read (`off < 0`, or `off + width > len`) **aborts**, the
same fail-closed policy as `slice[i]` — check `.len()` first. A read returns a Copy scalar carrying
no region; the `bytes`/`buffer` stay borrowed. (`draft.md` §12.)

Writable `slice<u8>` provides `set_u8(offset: i64, value: u8) -> ()`,
`set_i8(offset: i64, value: i8) -> ()`, and `set_S_E(offset: i64, value: S) -> ()`
for the same eight multi-byte scalars and `le`/`be` orders. A full-width range check precedes every
write. `fill(value: u8) -> ()` fills the slice; `fill_S_E(value: S) -> ()` repeats a scalar's exact
bits and aborts before writing if length is not divisible by its width. Empty slices are valid;
there is no `fill_u8` alias. `copy_from(source: slice<u8>) -> ()` borrows and copies an equal-length
source, rejecting overlapping or unknown backing at compile time and aborting on a length mismatch
before writing. These operations allocate nothing and preserve length, capacity and owner; they
require writable backing, which a `mut` header alone cannot grant. (`draft.md` §12; plan 65.)

Naturally aligned little-endian data also has one checked zero-copy view:
`slice<u8>.view_le<T>() -> Option<slice<T>>`, with `T` inferred from the complete
expected type and restricted to `u16`/`u32`/`u64`, `i16`/`i32`/`i64`, `f32`, or
`f64`. It returns `None` for a negative or non-multiple byte length or a pointer
not aligned to `T`; success preserves the pointer and divides the length by
`sizeof(T)`. `slice<T>.as_bytes() -> slice<u8>` is the total inverse descriptor
view. Both preserve source provenance and read/write authority, allocate
nothing, and copy no payload. A future big-endian target rejects `view_le` at
compile time. Packed, unaligned, or opposite-order data continues to use the
scalar `_le`/`_be` accessors. The view itself carries no automatic-vectorization
or final-machine-SIMD guarantee. (`draft.md` §12; plan 78.)

`buffer.filled(length: i64, value: u8) -> buffer` allocates exactly initialized
length, including zero, with capacity at least length. Nonempty construction
acquires one payload; initialization is O(length). The handle may allocate.
Negative/overflowing counts abort before allocation and OOM aborts. The existing
`buffer(capacity)` remains a best-effort empty read window.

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
storage directly. See [plan 131](impl/131-aligned-buffer-payload.md).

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

`b.append_filled(length: i64, value: u8) -> ()` is that family's append member:
it extends a `mut buffer`'s published window by exactly `length` bytes of
`value` in one growth. Zero length is a no-op; a negative or overflowing length
fails before any write, as in the constructor. No typed `append_filled_S_E`
suffix forms exist — `fill_S_E` overwrites an already-published window, while an
append form would need its own element-count grammar that no recorded program
requires yet.

Scalar `f32`/`f64` provide Pure allocation-free `to_bits()` returning `u32`/`u64`
and `is_finite()`, `is_nan()`, `is_infinite()` returning bool. Exact input bits,
signed zero and NaN payloads are preserved; classification includes subnormals
as finite and all quiet/signaling NaNs as NaN. Earlier arithmetic's unspecified
NaN payload remains unspecified. Vector receivers are excluded.

### JSON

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
`rows[i].field` and render options remain excluded. [Plan272](impl/272-indexed-json-records.md)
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
[R63 exact contract](impl/47-json-numeric-contract.md) is authoritative for JSON numeric conversion and encoder results.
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

```text
json.decode
json.encode
json.encode_bounded
json.doc
json.scan
```

`decode`/`encode` take no written type argument — the target type comes from
context (`u: User := json.decode(d)?`) or the value argument; Align has no
expression-position type-argument syntax (no turbofish); `scan`'s row type comes
from the binding annotation the same way. A scan row must be recursively Copy:
its complete reachable definition graph must require no `Drop`; among rows admitted
by the existing JSON decode schema, a direct or transitive owned `array<T>`,
`array<Struct>`, owning option payload, or owning union payload is rejected before
MIR or runtime construction with the exact diagnostic:

```text
`json.scan` row type '<row-type-source-spelling>' must be Copy; Move rows need per-row Drop before the scanner can reuse its row slot
```

An unsupported JSON field shape, such as an owned `string` or `array<string>` that
fails the existing schema whitelist, retains that schema diagnostic instead. The
diagnostic placeholder uses the declared public local/imported spelling with concrete
generic arguments; internal `$`-mangled and monomorph-interner names never appear.
This restriction is scanner-only; the declaration remains a valid ordinary type. This is the complete surface —
`validate<T>`, `token`, and `field_table<T>` are settled out (draft §18.1).

`json.encode_bounded(value, max_bytes: i64) -> Result<string, Error>` accepts exactly the same
typed values as `json.encode`, including the accepted direct-owned graph. Its nonnegative inclusive
ceiling counts emitted UTF-8 bytes; exact fit succeeds, while a negative limit or the first byte beyond the limit yields
`Error.Invalid` without a partial value or allocation beyond the ceiling. Success is byte-identical
to `json.encode` and owns its `string`. This typed declaration-order encoding is Align's canonical
artifact byte form; it is not RFC 8785 key sorting or a dynamic JSON canonicalizer.

The scanner generic boundary is concrete-row-only. Concrete generic monomorphs
such as `Wrap<i64>` remain eligible after row resolution, and ordinary generic
calls use expected-return propagation owned by `align_sema::Checker::check_generic_call`;
numeric `IntVar`/`FloatVar` retain deterministic `i64`/`f64` defaults. An
unresolved `Wrap<T>` / `json.scanner<Wrap<T>>` type argument inside a generic
function retains the exact resolver diagnostic `instantiating a generic struct
with a type parameter ('Row<…>' inside a generic function) is not supported yet`.
That unresolved-row capability is a separate compiler prerequisite, not an
implicit extension of the scanner surface.

### Templates

```text
template       // shipped plain scalar formatter
html           // deferred language form; implemented pkg.template is a separate opaque builder
json template  // deferred; json.encode owns shipped JSON formatting
raw            // no expression form; implemented only as pkg.template's explicit append function
```

### Parallelism

```text
par_map
reduce
chunks
task_group
```

No async/await in v1.
Leaving a `task_group`, including by early return or error propagation, joins its tasks before
captured frame-owned locals or enclosing-arena storage are released.
Its private runtime region stores spawned environments and result slots only. It is not a general
allocation arena: ordinary owned values keep individual ownership, and arena-only operations still
require an explicit `arena {}`.

`spawn` takes a lambda, not a bare call, and returns a `Task<R>`. `wait()?` is the single error
boundary: it joins every task and propagates the **lowest-spawn-index** `Err`. Its by-value captures
must be transitively worker-Send; a `region` capability reachable through a nested function-value
environment is rejected before the spawned environment is published.

Every initialized task is worker-eligible before `spawn` returns, including a singleton; finite
pool availability does not guarantee immediate execution or bounded latency. The waiter also
executes its own queued tasks, preserving nested progress without an idle worker. Arbitrary
cross-task blocking cycles are outside this guarantee.

Copy view captures share backing. Neither task nor caller may modify, exclusively access,
invalidate or release overlapping backing until the covering join completes. This protection
belongs to the group, survives discarded handles, and ends on either Ok or Err from that group's
wait; result access separately requires success. An inner wait cannot clear outer protection.
Existing borrow invalidation on owner moves remains. Task-local storage and copies containing no
borrowed backing remain independently writable. Helper and callback invocations obey the same rule.

A literal consumed by `spawn` may move a complete ordinary Move local with a self-contained
value graph, including `file` and direct Option/Result capture roots. Bare owned fixed-array
roots retain their capture exclusion. Evaluate all captures in
first-use order, then transfer ownership before publication. The worker receives ordinary owning
parameters; the caller's owner and backing aliases expire, including a shared alias captured by the
same task. Borrowed parameters, arena-owned storage and other native/resource owners reject.
Worker input cleanup covers every ordinary exit; returned owners use the task result lifecycle.
A file retains its original descriptor without reopen or duplication. Ordinary stored closures and
repeated pipeline callbacks remain Copy-only; exclusive-borrow capture stays excluded.
[Plan259](impl/259-task-owned-captures.md) defines the complete input/output transfer boundary.

`Task.get()` is valid only after a successful `wait()` on every reachable path for its task
generation. In a fallible group, the Wait Result may be handled directly or through a bare local,
copy/reassignment, block tail, `map_err`, or value-producing `if`/`match`/`else`/`loop`; only an
exact proof present on every result predecessor survives. `?`, Result `match`, and Result `else`
establish success only on their Ok continuation. Every earlier Wait Result for that drained
generation must also be proved successful; a later empty Wait cannot hide an unresolved or failed
one. Err invalidates every Task/Wait proof it covered. Every Spawn advances the current generation
and stales old Wait proofs. If a Wait was unresolved it also invalidates the covered Tasks;
otherwise the next successful Wait reauthorizes old and new Task handles. An unrelated
overwrite clears the local proof. Calls, returns, closure captures, imported values, and aggregate reconstruction do not
transport it; passing a Copy Result leaves only the caller's original local proof intact.
A later no-task Wait does not revoke completion already established for that generation, even when
its Result is left unhandled. Loop fallthrough reaches a fixed point before accepted breaks form the
exit, so an unresolved or failed Wait from an earlier iteration remains visible at every later
break.
Each Task is a Move handle whose compiler-known origin names its spawning group and generation. Local moves,
reassignment, block tails, and value-producing control flow preserve that origin; calls, returns,
captures, imports, and aggregate reconstruction do not. `get()` checks that exact still-active
group. A nested group preserves outer facts: its own `wait()` cannot authorize an outer Task, while
handling an outer Wait Result inside it updates the outer group. Task results are self-contained primitive values, string, buffer, file, ordinary dynamic scalar
arrays, AoS record arrays, records, tuples or sums. Their complete already-formed graphs may
compose independent Copy data, file ownership and owned string/buffer/array storage through records, tuples,
sums, Option/Result and fixed arrays. Inactive and zero-length payloads also participate.
Views, pointers, callables, boxes, task/region/resource handles, native handles other than file, and inline cycles reject;
dynamic headers may break recursive layout cycles. Root fixed arrays, vectors/masks, RNG,
Option and arbitrary Result stay excluded. `Result<R, Error>` retains the task-error boundary.
For Copy R, `get()` copies R and may repeat. For Move R, it consumes the handle and transfers
R once without cloning storage. Results outlive worker/group/capture/outer-arena storage;
worker-local arena owners cannot escape. After joining every task, group exit drops initialized,
untaken results in spawn order across all waits, including errors, before releasing group storage.
Taken results follow ordinary ownership and Drop. Slots honor target/source alignment and
ordinary type formation stays unchanged. [Plan228](impl/228-task-owned-results.md) owns this contract.
Exiting a group removes every proof that
names it, including proof on its block result; handling that Result outside cannot authorize an
outer Task. Proofs for still-active outer groups remain.

### Safety

Normal code:

```text
safe
```

Dangerous operations:

```text
unsafe
```

Only inside an unsafe block: the `raw.*` flat-memory ops
(`null`/`alloc`/`try_alloc`/`free`/`load`/`store`/`offset`) and
a foreign call. A C function is declared `extern "C" fn name(params) -> ret` (or a braced group) and
called like any other function, but only inside `unsafe` — foreign code is outside the safe core. An
`unsafe` block writes no memory which a shared `borrow` holds at that time. A
direct call or non-escaping pipeline/reducer/sort callback requires that lexical `unsafe`
invocation site. An extern declaration cannot become a first-class function value because the
function-value type carries no visible unsafe-call permission. The
declaration is bodyless and bound to the C symbol. Parameters admit integer and float scalars,
`raw`, `str`, numeric `slice<T>` (including `bytes`), and an eligible non-empty `layout(C)`
struct. Returns admit `()`, integer and float scalars, `raw`, and an eligible non-empty
`layout(C)` struct; views never return. A foreign call is a direct native `call` (no marshaling — Align is
AOT-via-LLVM with no GC), which is the keystone of the library strategy: `std`/`pkg` own the memory
wrappers and borrow C engines via FFI.

A trusted compile-time library producer may accept one exact named or non-capturing lifted Align
function and form a nominal static descriptor plus a producer-owned C-ABI trampoline. The producer
contract fixes the source signature, effects/provenance, native ABI, lifetime, cleanup, validation,
and malformed-input behavior. This forms neither a closure environment nor an ordinary function
value. Application source cannot construct the descriptor, obtain a callback pointer, choose an
arbitrary native signature, or use this narrow mechanism as general reverse FFI; callback views are
invocation-scoped and cannot escape the trampoline or cross a `spawn`/`par_map` worker boundary.
Direct, imported, and indirect helper calls preserve that non-Send fact or fail closed when it is
unavailable. (`draft.md` §15 for the extern/`unsafe` rules, §8 for the producer trampoline.)

A function containing `unsafe` is inferred Impure, so it can **never** be a `par_map` callee — the
danger stays visible and traceable.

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

`raw.store(p, offset, value)` and `raw.load(p, offset)` move one inferred flat value at a byte
offset. Store takes its type from `value`; load takes it from the expected result type. Admitted
values are primitive scalars, `raw` pointers, and eligible non-empty `layout(C)` structs. Pointer
slots therefore retain native handles without integer casts, while pointer validity, allocation
size, and effective type remain the enclosing `unsafe` block's obligation.
`raw.null()` is the sole explicit null-pointer constructor for native ABI arguments and sentinels;
its only non-`unsafe` spelling is the exact initializer of an immutable module constant. That
initializer is folded and emits no operation. Ordinary Align values still have no null model, and a
raw pointer is tested with `p.is_null()`.

A normal (non-`layout(C)`) struct has an **unspecified field order**: the compiler reorders fields by
descending alignment to eliminate padding (`{ a: i8, b: i64, c: i8 }` → 16 bytes, not 24), a
by-name-invisible cache-density win. A `layout(C)` attribute (`layout(C) Point { … }`, composes with
`align(N)`) is the escape hatch — it pins a struct to a stable, C-compatible flat layout (declaration
order, natural alignment, no reordering). Among structs, only such a struct may be written to / read
from `raw` memory (`raw.store`/`raw.load` of a whole struct) — the pointer-based FFI pattern. Its scalar fields must be
integers, floats, or `raw` pointers. Pointer fields retain native pointer size/alignment and are
non-owning Copy values: no implicit free, pointee copy, lifetime extension or dereference authority.
Ordinary raw fields use Plan236's non-owning carrier contract; generic C records remain rejected
([plan137](impl/137-c-layout-raw-fields.md)).

Fixed numeric fields `[P; N]` are also C-compatible when P is an integer or
floating-point C scalar and N is positive. Elements are contiguous inline values
with P's native size/alignment; ordinary C field and tail padding still apply.
They retain Copy semantics through raw storage and supported by-value foreign
calls. Zero-length C fields, bool/char/raw-pointer arrays, nested arrays/records,
views and owning elements remain excluded; ordinary Align zero-length arrays
are unchanged. Naked fixed arrays do not become extern parameters or results.
[Plan233](impl/233-c-record-fixed-arrays.md) owns the fixed-field contract.

On **little-endian LP64 x86-64
Linux (SysV AMD64, GNU/musl)**, records up to 16 bytes use non-padding INTEGER/SSE
eightbytes when every argument class fits. Larger or register-exhausted arguments
use typed byval stack copies aligned to max(record alignment,8), consuming no
registers. Failed aggregate assignment preserves both classes for later arguments.
Large results use typed sret storage at record alignment; its hidden pointer
consumes the first GP argument register (plan139).

**Little-endian LP64 ARM64 Linux/macOS** supports the complete existing flat
record domain by value, including explicit alignment, large records and exhausted
registers (plan138). Homogeneous floating-point records follow the platform rule;
other small records use integer/aggregate coercions. Large arguments use distinct
aligned caller stack copies and large results use caller result storage. Native
parameter writes do not mutate the source; no heap allocation, pointee ownership
or Drop is introduced. Full padded scratch is reused across loop iterations and
native code may not retain its pointer beyond the call. Declaration/call scalar
extensions and aggregate attributes agree. The same Copy, scratch and native
write-isolation rules apply to both ABI families. Source record-value declarations
cannot redeclare fixed compiler/runtime symbols. Unsupported targets, including
x32/ILP32 and unknown OS environments, fail before LLVM function declarations;
other target ABIs remain deferred.

An `align(N)` attribute (`align(N) S { … }`, a power of two, composes with `layout(C)`) over-aligns a
struct's storage — the max of `N` and the natural alignment, so it never under-aligns — for SIMD /
GPU / DMA / page-aligned interop. It also rounds the type's **size** up to `N` (as C does), so a fixed
array `[align(64) S]` has a tight, over-aligned element stride (every element stays `align(N)`). The
same prefix on a **numeric scalar-array binding** (`align(64) data := [...]`, int/float elements)
over-aligns that array's storage — the aligned-vector-load enabler: a `vecN<T>` load of a whole borrow of the binding at a provably
`N`-aligned offset (e.g. `data[..].load(0)`) is emitted as an aligned load; any other offset stays a
plain element-aligned load (the alignment is never over-stated).

A `str`/`slice`/`bytes` view is FFI-safe as a **parameter**: it lowers to its data pointer (C
`char*`/`void*`), the length passed separately by the caller (`s.len()`) — the C `(ptr, len)` idiom.
A view is not a valid return type (a bare pointer has no length), and it is not NUL-terminated (only
hand it to length-based C functions).

An `extern "C" link("name")` clause names an external library to link (`-lname`), beyond the
always-linked libc/libm — the visible dependency the `std`/`pkg` C-engine wrappers ride on. A block
names one library; a repeated name links once.

An FFI wrapper may declare an opaque Move resource:

```align
import pkg.db.internal.resource

pub resource conn = pkg.db.internal.resource.drop_conn
```

The hook is a `pub fn(raw) -> ()` in the package's allowed `internal` subtree and performs native
destruction inside an `unsafe {}` body; there is no `unsafe fn` syntax. The resource-declaring
producer synthesizes a non-user-callable hidden support thunk whose symbol/ABI fingerprint crosses
interfaces, so imported cleanup remains linkable without importing the internal module. The thunk
runs exactly once on ordinary cleanup. Construction/raw extraction/ownership transfer are
restricted to the declaring module's descendant subtree; a safe public API exposes neither `raw`
nor manual destroy. The raw-only Drop-hook module need not import the declaring module, so the
privilege does not create a module cycle. `resource_ref<R>` is a Copy view tied to the owner
generation and is
invalidated by owner move/Drop or mutable borrow. Resources are non-Send by default.

`resource.into_raw` accepts only a standalone initialized resource local or by-value resource
parameter owned by the current function. Fields, elements, projections, borrowed/out parameters,
and temporaries are rejected so raw transfer does not require per-field ownership bits.

`resource.from_raw_borrowed(ptr, parent_ref)` creates a Move child resource tied to one parent
generation, so the parent cannot move/drop before the child. The private unsafe
`resource.view_from_raw(owner_ref, ptr, len)` returns an `Option<str>` or
`Option<slice<FFIScalar>>` tied to that generation after shape/alignment/UTF-8 checks; foreign range
validity remains the wrapper's unsafe obligation. No owner-free safe raw-to-view conversion exists.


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

Deliberately deferred beyond the shipped FFI slices (draft §15): target ABIs
other than LP64 x86-64 Linux and LP64 ARM64 Linux/macOS;
`bool`/`char` as FFI types (use the integer types — a C `char` is `i8`/`u8`, a `char32_t` is `u32`;
Align `char` is a Unicode scalar, not a C `char`), and a typed pointer cast `raw.ptr_cast<T>` (waits
on typed pointers).

### Modules / imports

A prefix-accessed library namespace must be `import`ed before use — a file's header lists the
capabilities it reaches ("nothing hidden"):

```align
import core.json
import std.fs
```

Using `json.*` / `fs.*` / `io.*` / `log.*` without its `import`, or importing a non-existent
module, is a compile error. The language-syntactic core (`Option`/`Result`/`?`/`else`, `arena`, the
array pipeline, numeric methods, `template`) is always in scope and needs no import. `core` is
language-intrinsic and `std` the OS boundary; both are compiler builtins today. FFI is shipped, but
the remaining std-in-Align and distribution prerequisites keep that migration future work without
changing these module contracts.

A program also spans **user modules**: a non-entry file declares `module geom` and exports
functions and types with `pub`; `import geom` resolves by filename to `geom.align` in the entry's
directory (nested `import util.math` → `util/math.align`). A cross-module reference is qualified —
`geom.area(...)` for a function, `geom.Point` for a type — reaching only `pub` members; a bare name
resolves within the calling module (an imported type must be qualified). A qualified `pub` function
may also be passed to a pipeline/reducer (`xs.map(geom.area)`) or bound as a function value
(`f := geom.area`) under the same import and visibility rules. Its function-value type retains
`ByValue`/`Out`/`Borrow`/`BorrowMut` for every parameter plus inferred
return-borrow/region/capture provenance and the Move-return cleanup ABI; indirect calls do not erase
modes, provenance, or ownership. Each module has its own
function and type namespace, so two modules may reuse a name. A `pub` item's signature may name only
`pub` types (a `pub` fn's params/return, a `pub` struct's fields, a `pub` sum type's payloads;
transitively, through arrays/tuples/generics) — a private type cannot leak through a public interface,
so a module's public interface is self-contained. A **generic** `pub` fn's *body* is part of its
interface (its template is instantiated in importers), so it may reference only `pub` same-module
items — a private same-module fn/type/const in a generic `pub` body is rejected. The import graph must be a DAG —
cyclic imports are a compile error. An imported sum type's variant is constructed with the fully
qualified type receiver: `geom.Color.Red` or `geom.Color.Code(40)`. (`draft.md` §17.)

Bare type lookup first checks a declaration in the current module, then the closed compiler-provided
alias table defined under Error handling. Thus a non-entry module may reuse a builtin's bare type
name without taking that name away from any other module. Provider-qualified builtin lookup follows
that table's exact import rule, while the entry module still rejects an unmangled canonical
collision.

Hermetic input discovery includes reachable `.align` units and exact static files explicitly
registered by compiler-known constructors. Such a constructor cannot scan directories, run code,
read environment state, or contact the network. Static file content hashes participate in the owning
unit's cache/implementation identity.

**Packages (the `pkg` layer).** A *package* is a distribution-layer subtree under `pkg/<name>/` (root
`pkg/<name>.align` + optional submodules), discovered from imports + the filesystem with no manifest —
the compiler adds no new concept, only two pure path rules on import edges: (1) the **`internal`**
rule — a module path containing an `internal` segment is importable only from within the subtree
rooted at that segment's parent (`pkg.web.internal.router` reaches out to `pkg.web.*` only); (2)
**layering** — a `pkg/` module may import only `core`/`std`/`pkg`, never the consuming project. The
first import segment is a trust tier (`core`/`std`/`pkg`/project); calls stay fully qualified
(`pkg.web.get(...)`) with no aliases. Vendoring is copying the subtree; one version per tree by
construction. (`draft.md` §17 "Packages" / §18.3.)

### Formatter and lints

The official formatter is **mandatory**. It normalizes only meaningless variation — spacing, `;`
placement, trailing commas, alignment — and deliberately does not force the one-line versus
multi-line choice.

Implemented checks cover huge struct copies, unnecessary heap allocation for immediate reads or
non-escaping read-only boxes, intermediate arrays before sum, unused imports, lossy conversions,
and wasteful default array element types. Discarding a `Result` as a statement is a compile error.
Allocation-in-loop, unnecessary-clone, branch-in-hot-loop, string re-scan, general implicit-copy
and index-walk-in-loop warnings remain deferred. (`draft.md` §16.)

An immediate numeric `.to_array().sum()` without intervening stages emits
structural advice at the materializing source expression. Named/indirect arrays
and other terminals stay silent; identical text/span pairs appear once per
diagnostics owner. It changes no execution and performs no automatic rewrite.
[Plan98](impl/98-immediate-materialization-lint.md) fixes the exact contract.

## Core library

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
language-intrinsic global (like `builder()`), listed as a core area rather than an `import` target.

Constructor expressions are `array_builder()`, `array_builder(capacity)`,
`array_builder(out)`, and `array_builder(out, capacity)`; the expected binding
supplies T. Capacity is i64 and defaults to zero. It reserves at least that many
pushes without growth, leaving initialized length zero. Negative counts and
count × stride/target-size overflow abort before allocation; OOM aborts.
Arguments evaluate once in order. Element and region rules remain unchanged.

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

`array_builder<T>()` retains its individually owned heap/zero-copy-freeze form.
Besides Copy scalars and `string`, it accepts nonempty naturally aligned declared records composed
recursively of Copy scalars, inline `[P; N]` fields for primitive Copy scalar P (including N=0),
owned `string`, the same record class, `Option<T>` over the accepted
field grammar, and `array<E>` whose element is a Copy scalar, `string`, or an accepted record.
Options may nest; arrays of options or arrays remain outside the type representation. Such records
contain no views. A Move record is pushed only when every reachable string and dynamic-array owner
is free-standing. A complete Move-record rvalue from a local, fresh literal, function result,
value-carrying branch/match/else, transparent block, or successful `?` unwrap (including
`map_err(...)?`) can be pushed;
push moves and nulls the selected source, while an incomplete, borrowed, already-consumed, or
allocation-mode-ambiguous source rejects before growth. Unfinished-builder Drop recursively cleans
the initialized prefix in both stack-local and boxed-header modes, including active Options,
string-array elements, and arrays of Move records; build transfers the same buffer to the ordinary
deeply dropped `array<T>`. `append` remains Copy-scalar-only. The nominal
type plus its versioned interface graph and compiler Drop plan is the sole record identity; two
same-shape declarations remain distinct and no runtime record descriptor is exposed.
`array_builder<T>(out: region)` is the caller-region form for recursively plain values. It uses
arena chunks with no hidden heap allocation and performs one documented compacting pass at
`build()`. Shorter-lived views must first use `clone_in(out)`. Both forms remain one Move owner and
a helper may push through a `borrow mut` parameter but cannot store, return, or consume that borrowed
builder. The heap owner may move through an ordinary typed parameter or return; the region-backed
owner cannot outlive its explicit region and therefore retains its existing boundary restrictions.

Fixed primitive fields add no child allocation or Drop obligation. A record whose complete
size is zero retains that exact stride: heap construction/growth allocates no element payload,
push counts initialized values without reading bytes, and freeze returns an array with that
logical length. Counts and bounds remain checked. A complete fixed field can be read as an ordinary Copy value, for example
`shape := values[i].shape`, then indexed or sliced through that local. [Plan232](impl/232-indexed-fixed-field-values.md)
also admits direct independent Copy indexing such as `values[i].shape[j]` by taking the complete
field snapshot before evaluating `j`. Retained indexed-field slices and additional borrowed-payload
admission remain separate. [Plan231](impl/231-fixed-scalar-heap-fields.md) owns heap-field storage.

R78's request for payload-free enum fields remains deferred/PROPOSED; the
closed enum-field exclusion above is unchanged. [Plan 56](impl/56-r77-r83-composition-plan.md) records
the assessment and plan 23's unmet reopening prerequisite. No enum-field
admission, layout, ownership or cleanup change is selected for this batch.

`core.hash`: one canonical non-crypto mixer (`wyhash`) over a byte view — `hash64(str|slice<u8>) ->
u64`, `hash128(...) -> (u64, u64)`. No `Hash` trait; deterministic within a build; not crypto/DoS-
resistant (crypto → `std.crypto`). `core.bitset` borrows low-bit-first byte storage with `bitset.view(bytes, count)`. Index, indexed assignment, range, `len`, `count`, `any` and `all` operate on logical bits. Windows share the backing and its write authority. [Packed bit reference](impl/core-design/bitset.md)

`core.codec` is the implemented canonical columnar data-batch format, not RPC. V1 uses the fixed
`ALNCOL01` envelope and at most 1024 ordered unique names over exactly `i64`, `f64`, `bool`, and `str` columns.
Its non-null child buffers match Arrow physical layouts: contiguous little-endian 64-bit values,
LSB-first bool bits, and signed i32 UTF-8 offsets plus data. The envelope is Align-specific, not
Arrow IPC/C Data. `codec.open(input: slice<u8>) -> Result<codec.batch, Error>` validates the complete canonical
input once without allocation; malformed input is `Error.Invalid`. The Copy batch and every name or
`codec.i64_column` / `codec.f64_column` / `codec.bool_column` / `codec.str_column` projection are
zero-copy and region-bound to the input storage generation. Metadata/kind lookup and every typed
column's `len`/`at` operations are total through `Option`; alignment-1 little-endian loads make
input-address alignment irrelevant.
`codec.encoder(rows)` is an explicit Move accumulator; its four transactional `put_*`
methods copy exact-length named columns, and consuming `finish()` returns an owned `buffer`.
Negative rows, empty/duplicate names, a 1025th column, length mismatches, and v1 limits return `Error.Invalid` before
mutation; OOM aborts. Nulls, nested/dictionary columns, compression, reflection, Arrow IPC/RPC, and
dataframe operations are outside v1. Exact bytes and rules: `impl/core-design/codec.md`.

## Standard library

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

`unix.listen(path: str) -> Result<unix_listener, Error>` and
`unix.connect(path: str) -> Result<unix_conn, Error>` open blocking filesystem
Unix streams. A bound listener's `accept() -> Result<unix_conn, Error>`
returns an independent connection. Both types are Move handles. Bound
connections lend `reader()` and `writer()` just like TCP. Empty paths,
embedded NUL and paths longer than 103 bytes on macOS or 107 on Linux
return `Error.Invalid`. No operation, including Drop, unlinks a path.

Under `std.net`, a TCP connection, listener or UDP socket returns its numeric address from
`local_addr() -> Result<net.endpoint, Error>`. Port zero requests an assigned port on bind or
listen. UDP `recv_from(buf)` returns a `net.datagram` with the stored byte count `n` and the
sender `peer`. Each endpoint owns its host string and port. A positive-capacity buffer can
receive an empty datagram, and a zero-capacity buffer returns `Error.Invalid` before receiving.

`std.io`: concrete builtin **Move** types `reader` / `writer` / `file` (each owns an fd, `Drop`
closes it) — one type, many constructors (`fs.open`, `io.stdin`, `io.stdout.buffered()`), not a
trait; `stream` is named but its surface is not yet specified. `io.stdout`/
`io.stderr` are `writer`; `io.stdout.buffered()` unifies buffering into `writer` rather than a
separate type. `r.read(b: mut buffer) -> Result<i64, Error>` fills `b` up to its capacity (0 =
EOF); `w.write(str|bytes|builder)` / `w.flush()`; `io.copy(r, w) -> Result<i64, Error>` is always
`O(buffer)` memory (a portable fixed-buffer loop is the v1/reference; a `sendfile`/`splice`/mmap
fast path may follow without an API change). `bytes.as_str() -> Result<str, Error>` is the one
bytes→text boundary: it validates UTF-8 and returns a zero-copy `str` view region-bound to the
receiver.

`file` is the **random-access** handle: every access carries an explicit offset, so there is no
cursor and no `seek` (hidden mutable state). `fs.create_rw` / `fs.open_rw` grant read+write access;
`fs.open_ro(path: str) -> Result<file, Error>` opens an existing ordinary path O_RDONLY|O_CLOEXEC
without creating or truncating it. `f.pread(b: mut buffer, off)` reads one window,
`f.pwrite(data: bytes, off)` writes all of `data` (extending past EOF), and `f.len()` is a live
`fstat`. A **negative** `pread`/`pwrite` offset aborts before access-mode checks. Read-only `pwrite` returns
`Error.Denied`, including empty data, using the descriptor's kernel-owned mode. Path UTF-8/NUL
validation precedes filesystem work; empty paths keep OS mapping. The fixed errno table, Move
fd ownership, Drop and single-threaded rules are unchanged; the result retains no path view.
The constructor allocates only the existing handle shell and ephemeral native path, with no read
buffer or mmap (plan 84).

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


`fs.create_rw_exclusive(path: str) -> Result<file, Error>` creates a regular file with one
O_RDWR|O_CREAT|O_EXCL|O_CLOEXEC|O_NOFOLLOW open, mode 0644 subject to umask. Every occupied
final entry, including live/dangling symlinks and special files, returns Code(native EEXIST)
without opening, following, truncating, replacing or removing it. Parents use ordinary
resolution; no exists/stat preflight, parent creation or fallback is added. Empty, invalid
UTF-8 and NUL paths are Invalid before filesystem work; other failures use the fixed errno
table. The Impure call borrows the path only during acquisition and allocates only the
native path copy and existing Move File shell. Methods/Drop are unchanged; Drop closes
without removing partial output. The local ext4/tmpfs Linux and APFS macOS acceptance floor
has one competing-creator winner; no confinement, rollback or durability is promised (plan 85).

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

**Line reads** are explicit because they need lookahead: `r.buffered()` upgrades a reader (the read
dual of the buffered writer), and `read_line` is a **buffered-reader-only** method. It fills `b`
with the line body, exactly one `\r?\n` already stripped, and returns the bytes consumed including
the terminator (0 = EOF). Unlike `read`, it **grows** `b` as needed, up to an inclusive 64 MiB stripped-body cap
(`Error.Invalid` beyond it), checked before each output append. A possible CR terminator is held
without allocation across refills, so exact-cap CRLF is independent of refill boundaries. Existing
larger reservations and allocator spare are retained; this is a body-length bound (plan 102). The per-iteration line view (`buf.bytes()` / its `as_str()`) must not
be hoisted across iterations — the next `read_line` overwrites `buf` — so `.clone()` a line you keep.

**A v1 restriction:** an owned handle (`reader`/`writer`/`file`/`buffer`, and a buffered
`io.stdout.buffered()`) must be bound to a local before a method call — `w := fs.create(p)?` then
`w.write(d)?`, never `fs.create(p)?.write(d)?` — because an unbound owned temporary never runs its
`Drop`. The unbuffered borrowed standard streams own no fd and may be used inline. All native
buffer-fill operations (`read`, `read_line`, `pread`, `recv_from`, `crypto.random`) additionally
require the buffer argument to be a bare local declared with `mut`; temporaries and immutable locals
are rejected before the operation is formed.

`std.fs`: `read_file`/`write_file`/`open`/`create`/
`create_exclusive`/`rename_no_replace`/`open_beneath`/`open_beneath_single_link`/`create_exclusive_beneath`/`create_private_temp_dir`/`remove_empty_dir`/`exists`/`remove`/`read_dir`, plus `create_rw` / `create_rw_exclusive` / `open_rw` / `open_ro` / `open_ro_regular`
(the positional `file` constructors), `read_file_view` (a `str` mmap view — requires an enclosing
arena, escapes via `.clone()`) and `read_bytes_view` (its binary sibling — the same arena mmap
without UTF-8 validation, returning a `bytes` view so a GGUF/binary asset maps zero-copy).
`read_dir` returns owned strings and **excludes** any entry whose name is not valid UTF-8, so a
listing can silently be short. `fs.create_exclusive(path: str) -> Result<writer, Error>` creates
one new regular file with native exclusive-create semantics; an occupied final entry, including a
symlink or special file, returns `Error.Code(native EEXIST)` without opening, truncating, replacing,
or removing it. The returned writer uses the existing Move/Drop contract and a failed write may
leave a partial file for explicit caller cleanup. `fs.rename_no_replace(source: str,
destination: str) -> Result<(), Error>` performs one native no-replace rename and never follows,
removes, or replaces an occupied destination. It moves the source entry as the OS does, maps
native failures through the fixed errno table, does not emulate cross-device or unsupported
filesystems, and makes no crash-durability or pair-transaction promise. Both operations borrow
NUL-free valid UTF-8 paths for the call; validation and ephemeral NUL-terminated marshalling occur
before the native operation, with source before destination for rename. A checked capacity
overflow is `Error.Invalid`; actual allocation failure is terminal OOM. `std.fs` does not classify
filesystem types or hide a publication cleanup lock.
`fs.open_beneath(root: str, relative: str) -> Result<reader, Error>`,
`fs.open_beneath_single_link(root: str, relative: str) -> Result<reader, Error>`, and
`fs.create_exclusive_beneath(root: str, relative: str) -> Result<writer, Error>` validate both
complete paths, then walk from a retained root without following root, intermediate, or final
symlinks. The second path is strict and relative. The input constructor requires and revalidates
the same regular final file before returning the existing owned reader and reads no bytes itself;
the output constructor performs one exclusive create from the retained final parent and returns the
existing owned writer. They do not change cwd, retain a global root, publish a directory handle,
create parents, normalize paths, or add rollback, durability, or transaction behavior. Missing,
denied, invalid/type, and other native failures use the fixed `Error` mapping, and every ephemeral
path copy and traversal descriptor is released on recoverable failure. A same-final open/create pair
has no implicit exclusion or byte snapshot: open may return `NotFound` before creation or acquire
the new regular inode while its writer is live, so immutable-input consumers reject that overlap.
The single-link constructor runs the complete `open_beneath` sequence, then uses that sequence's
opened-descriptor `fstat` record to accept exactly `st_nlink == 1`; every other link count is
`Error.Invalid`. It adds no second syscall, returns the same reader, and exposes no metadata. The
ordinary constructor keeps accepting hard-linked regular files, and neither operation prevents
link-count or byte mutation after return.
`fs.create_private_temp_dir(prefix: str) -> Result<string, Error>` accepts an exact 1..=64-byte
ASCII alphanumeric/underscore/hyphen prefix (the first byte is alphanumeric), selects `/tmp` on
Linux or `_CS_DARWIN_USER_TEMP_DIR` on macOS without environment input, and atomically creates a
`0700`-or-narrower directory named by the prefix plus 128 random bits. Only that platform-owned root
spelling is canonicalized before strict traversal, consuming macOS's terminal slash and `/var`
compatibility spelling. It returns the owned canonical absolute
path, never reuses an occupant, and bounds collision retries at 128. Output allocation precedes
filesystem mutation. Interrupted random reads retry, a negative failure uses native-error mapping,
and zero progress is `Error.Invalid`. `fs.remove_empty_dir(path: str) -> Result<(), Error>` accepts only an absolute
strict path, retains and revalidates every ancestor and the final no-follow directory, and removes
only the empty directory selected by one descriptor-relative `AT_REMOVEDIR` call. It does not
recurse or remove a symlink/file/special entry. That syscall is the final namespace linearization
point; the path-only API does not claim descriptor-bound deletion against a hostile process with
the same OS identity.
`std.path`: `join`/`normalize` (owned), `base`/`dir`/`ext` (zero-copy
substring views). [`std.shm`](impl/std-design/shm.md) provides named fixed-size
regions. Create/open return one Move attachment. Read_into copies a snapshot,
write publishes against its expected generation, and unlink removes the name.
Inspect and edit give an action scoped read-only or mutable access under a
whole-region lock without copying the payload. Inspect returns the computed
i64. Edit checks then advances the generation on normal return.
Drop detaches. Only len is Pure. `std.process`: `spawn`/`wait`/`kill`/`exec`, `exit` (runs cleanup) vs `abort`
(immediate `_exit(1)`), `cpu_count()`, and the `command` builder — `process.command(cmd, args)` plus
`cwd`/`env`/`env_clear`/`timeout_ns` setters, the optional per-stream
`max_capture_bytes(limit)` bound, `run() -> Result<run_output, Error>` for UTF-8 text capture, and
`run_bytes() -> Result<run_bytes, Error>` for arbitrary bytes. Both output handles expose `status()` as
a Copy `process.wait_result`; `stdout()`/`stderr()` are region-bound zero-copy views. An unset capture bound
preserves the existing unbounded behavior; explicit `0` permits only empty streams, exact-limit output succeeds,
and overflow signals the owned process group when present, kills and reaps the direct child, discards
partial output, and returns `Error.Invalid`. The timeout deadline remains active through direct-child wait after pipe EOF; hard
pipe/wait failures signal an owned group when present, kill/reap the direct child, and return
`Error.Code` without partial output.
The **R65 contract** is fixed by [plan 50](impl/50-r65-process-capability-handoff.md)
and [plan 49](impl/49-native-process-contract.md).
It replaces numeric child wait/capture status with one typed termination/optional
RSS result, adds native Linux/macOS live read/readiness/group/file-output/signal
and process-table operations, and uses existing writable out admission. Explicit
Linux-only sealed files, fd-selected images, namespace inheritance and exclusive
child_scope supply verified launch and descendant reap/absence. The caller owns
supervision and cleanup policy. No privileged deployment or implicit sandbox is
introduced. Common child operations are implemented first; signal subscriptions
and Linux-only authority follow the capability order in plan 50.

`std.http` servers expose `srv.max_request_body_bytes(limit: i64) -> ()` on a
bound `http_server`. Zero restores the 1 GiB inbound body default; a positive
value up to 1 GiB limits receive growth. An explicitly over-limit request
closes its connection and returns `Error.Invalid` from `accept()` while the
listener remains usable. Other malformed requests are skipped. The full
contract is in `docs/impl/std-design/http.md`.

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

`http.tls_client(origin: str, trust_pem: bytes, certificate_chain_pem: bytes, private_key_pem: bytes, crls_pem: bytes, resume_sessions: bool = false)` returns `Result<http_client, Error>`. With explicit roots and empty CRLs, the optional final boolean enables single-use session resumption for up to 90 seconds after full authentication, within certificate and session validity. Its verified HTTPS origin, optional private trust store, optional mutual TLS identity and offline CRL policy remain fixed through ownership transfer and borrowed package calls. A CRL-enabled client verifies a fresh connection per request. [HTTPS client contract](impl/269-private-http-client-tls.md)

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
[Multiplexed response streams](impl/284-http2-streams.md) and
[HTTP/2 client contract](impl/279-http2-client.md)

`std.http` HTTP/1.1 whole-body clients expose
`cl.max_response_body_bytes(limit: i64)` and the request-local
`r.max_response_body_bytes(limit: i64)`. Zero clears/inherits; a positive request value only
narrows the client or fixed 1 GiB default, and an invalid value aborts before mutation. The selected
cap is enforced during Content-Length, chunked, and close-delimited receive. Exact fit succeeds;
the first recognizable explicit-cap excess returns reserved `Error.Code(-1)`, publishes no partial
response, and closes the connection. Bodyless `HEAD`/`204`/`304` metadata is validated but not
compared with the payload cap. With a 262,144-byte cap, live Align-owned response storage is bounded
to 557,056 bytes. The exact framing/error/allocation matrix is in
`docs/impl/std-design/http.md`.
The implemented post-`pkg.db` client streaming surface adds only
`cl.request_stream(req) -> Result<http_read_stream, Error>`: the Move result borrows its client,
retains the final status/header views, and fills a caller-owned fixed-capacity `buffer` with
de-framed body bytes through `read` (`0` = complete). Exact self-delimited completion may return the
connection to that client's pool; mid-body Drop closes without hidden drain. An explicit selected
body cap remains cumulative, while an unset stream has no total cap because it does not materialize
the body. Each `read`/`next` receives a fresh 262,144-byte chunk-framing work allowance. The complete
finite storage grammar is `C ::= stream | Option<C> | Result<C,N> | Result<N,C> | Result<C,C>`,
where `N` contains no stream. Only builtin-tag edges carry the client dependency; every other
storage edge, including anonymous tuples, fails closed under an exhaustive type-discriminator
classifier. `C` may be a local, by-value/borrow/borrow-mut parameter, or function result;
out/global/constant/user-native and borrowed owning-projection positions reject. Captures and
parallel transport are rejected. `request_stream`/`read`/`next` are Impure, while the
ownership-only `sse` transition and state/head getters are Pure. Consuming
`sse()` yields an `http_sse_stream`; `next(buffer)` returns
`Result<Option<http_sse_event>, Error>` with WHATWG-decoded `event`, `data`, persistent
`last_event_id` string views into the fresh output-buffer generation and inline Copy `retry_ms`.
Control-only ID/retry changes commit at a blank line; data-bearing changes commit only with event
publication, and a terminal failure or incomplete EOF rolls back the pending block while preserving
earlier commits. It adds no automatic status/media-type policy, redirect, reconnect, sleep, or
`Last-Event-ID` request; stream accessors still expose committed control-only updates. Either explicit
body or event-output bound uses `Error.Code(-1)` with no partial publication and a closed
connection. Separately, one `next` may scan at most its output capacity plus 262,144 de-framed
source bytes, including ignored and control-only fields; exceeding that structural work guard is
`Error.Invalid`. The exact contract is the client-streaming ledger in
`docs/impl/std-design/http.md`; the surface was implemented on 2026-08-30.
`std.env`: `get(name: str) -> Result<Option<string>, Error>` returns `Ok(None)`
for an unset name and independently owned UTF-8 text for a present value,
including `Ok(Some(""))` for empty. Empty/NUL/`=` names and invalid UTF-8 native
values are `Error.Invalid`, validated before lookup or output allocation as
applicable. Names borrow for the call with transient native scratch; only
nonempty success allocates an output payload. `set` returns `Result<(), Error>`;
mutation must not overlap environment access. `args` comes solely from
`main(args: array<str>)`, there is no `env.args`. `std.time`: one `i64`-nanosecond timeline, no
`Duration` type — `now()`
(wall), `instant()` (monotonic), `sleep(ns)`. Recoverably fallible `std` functions return
`Result<T, Error>`; absence-only queries may return `Option<T>`, total operations return their value
directly, and programmer errors abort. A failing syscall in a `Result`-returning operation maps
through one fixed errno table (`ENOENT`→`NotFound`, `EACCES`/`EPERM`→`Denied`, `EINVAL`→`Invalid`,
else `Code(errno)`). `Error.Timeout` is **not** in that table — an `ETIMEDOUT` from an unrelated
syscall still maps to `Code(errno)`; `Timeout` is produced only where a deadline is enforced
explicitly (a `command`'s `timeout_ns`, an `std.http`/`std.net` I/O timeout).
(`draft.md` §18.2, M9.)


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
The exact bounded grammar, endpoint, ABI and ownership contract is in `impl/std-design/time.md`.

`std.encoding`: `base64`/`base64url`/`hex`/`percent` (RFC 3986 URI components — everything outside
the unreserved set becomes `%XX`) / `form` (`application/x-www-form-urlencoded` — the same rule but
space is `+`; encode one key or value at a time, the `=`/`&` joining them are structure) encode+decode,
plus `percent_encode_path` (encode-only; owned output, call-borrowed bytes/str/string,
preserving `/` and unreserved bytes without decoding or normalization).
`html_escape(data: str) -> string` auto-borrows owned strings; raw bytes require
explicit `.as_str()?` conversion. It replaces `& < > " '` with entities for HTML
element text or quoted attribute content and preserves other UTF-8 bytes,
including NUL. Output owns independent storage. Invalid native text or detectable
malformed extent aborts before allocation. It is encode-only: reversing HTML
requires a parser's complete entity table. Decoders return owned `buffer` values
with no UTF-8 guarantee; invalid encoded input returns `Error.Invalid`.
`utf8_valid` tests byte-view validity without converting it. `std.rand`
(non-cryptographic): `rand.seed()`/`seed_with(s)` produce a **Copy** `rng` value (state-only, no
fd — unlike `reader`/`writer`); `r.next()`/`r.range(lo, hi)`/`r.shuffle(out xs)`/`r.sample(xs, k)`
require a bound mutable local receiver. Ordinary concrete, nested and generic
record fields may hold `rng`. Copies preserve the exact four-word state (internal
size 32, alignment 8) without allocation or reseeding; other fields keep their
ownership/lifetime rules. Advance a field through an ordinary `borrow mut rng`
function parameter, preserving mutable-place exclusivity; direct
`state.random.next()` receivers remain excluded. Containing records compose in
existing record positions without granting direct RNG scalar collection/tagged
payloads, SoA, JSON, C layout/FFI, RegionPlain or heap record builder admission.
Only `rand.seed()` is OS-seeded (via `getrandom`/`urandom`; a failure aborts
rather than surfacing a `Result`) — `seed_with(s)` is **deterministic**, for tests and
reproducibility. `lo >= hi` (`range`) and `k < 0` or
`k > xs.len()` (`sample`) are programmer errors and abort at runtime, like out-of-bounds indexing.

`std.compress`: `gzip_decompress(data: bytes, max_bytes: i64 = 1073741824)` and `zstd_decompress(data: bytes, max_bytes: i64 = 1073741824)` return
`Result<buffer, Error>` with independently owned output after consuming the entire borrowed input.
Calls of codecs are Impure. Concatenated gzip members and current ordinary/skippable zstd frames are accepted;
skippable frames contribute no output. Empty input, legacy zstd, corrupt/truncated later data and
trailing bytes (including gzip zero padding) return `Error.Invalid` without partial output.
The inclusive caller limit (default 1 GiB) on aggregate payload permits gzip/zstd exact-cap empty/skippable suffixes and does not
bound native workspace or RSS. Native resource/output allocation failures retain `Error.Code`;
final header OOM retains terminal runtime policy. Exact admission and error precedence are in
[the compression design](impl/std-design/compress.md).

`compress.crc32(data: bytes, previous: u32 = 0) -> u32` is the CRC-32 of gzip, PNG and ZIP. Pure, no
allocation, no error. `previous` is the checksum of the bytes before `data`, for a checksum in parts.

`zlib_compress` / `zlib_decompress` and `deflate_raw_compress` /
`deflate_raw_decompress` complete the same family. Compression takes `(data: bytes,
level: i64)`; decompression takes `(data: bytes, max_bytes: i64 = 1073741824)`; all return `Result<buffer, Error>`.
The libz modes are 15 and -15. Both decoders require exactly one complete stream,
reject trailing bytes or a second stream, and share the cap/ownership/error rules.
Zlib checksum or dictionary failures are Invalid; final raw-byte padding is allowed.
Levels 0..=9 are accepted; other levels abort before native initialization.
Zlib, raw DEFLATE and zstd additionally accept an optional third `dictionary: bytes` after an explicit level or output limit. Zlib and dictionary-ID-bearing zstd frames check the supplied dictionary. Raw DEFLATE and ID-free zstd frames can decode different bytes with a wrong dictionary. An empty dictionary selects ordinary framing.
Each format also supplies `_compress_to(reader,writer,level)` and
`_decompress_to(reader,writer,max_bytes = 1073741824)` returning `Result<i64,Error>` for
output bytes accepted. These borrow bound handles or unbuffered standard streams and leave flushing
to the caller. The same optional dictionary follows an explicit level or limit except on gzip.
Stream limits admit all nonnegative i64 values. Late errors can leave partial output. Two bounded
64 KiB payload windows suffice regardless of total size.

All four decoders accept the optional second i64 argument `max_bytes` in `0..=1073741824`.
Its default is 1 GiB. Invalid limits abort after ordered operand evaluation and before
input inspection/native initialization. Zero accepts valid empty-output streams; excess
output is Invalid. Output allocation requests and payload-buffer spans are clamped to
the limit, with a separate one-byte stack probe. Allocator rounding, realloc overlap,
native workspace, buffer headers and RSS remain outside the bound. Input stays live
through limit evaluation; output is not preallocated to the full declared limit.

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
contract is [plan 41](impl/41-incremental-sha256-plan.md).

`crypto.blake3(data: bytes) -> array<u8>` borrows its input and returns 32 independently owned bytes. The unkeyed one-shot operation is Impure and uses the official BLAKE3 C provider.

`std.crypto`: EVP-backed operations use OpenSSL libcrypto, linked only when a used capability
requires it. Most work with OpenSSL 3.0; `argon2id` requires the `ARGON2ID` provider added in OpenSSL 3.2
and returns `Error.Code` when it is unavailable. The designed asymmetric extension adds distinct
Move private/public key types for RS256, ES256, and Ed25519; canonical unencrypted PKCS#8 v1
`PrivateKeyInfo` version-zero private PEM, canonical SPKI public PEM, and already-decoded JWK public
constructors; and per-algorithm sign/verify functions. `OneAsymmetricKey` and relabeled PKCS#1/SEC1
DER reject; the private path uses a PKCS#8-specific decoder and cleanses every wrapper-owned decoded
or re-encoded private DER buffer before free.
RS256 is PKCS#1 v1.5 with SHA-256, ES256 is P-256/SHA-256 with raw 64-byte `r || s`, and Ed25519 is
pure Ed25519. Each key owns an isolated OpenSSL context with the built-in default provider pinned by
exact `provider=default` fetches and provider-pointer checks; global provider configuration cannot
substitute it. Ed25519 construction independently validates canonical RFC 8032 point recovery and
rejects small-order public points instead of trusting provider `public_check`. Sign/verify borrow the
key; malformed constructor/internal-ABI input is `Error.Invalid`. OpenSSL error queues are isolated
per call; only the closed input-rejection set maps Invalid, while empty/unknown/resource/internal/
fetch failures map `Error.Code(0)`. Every post-view signature mismatch is
`Ok(false)`. Construction is trusted setup without a timing promise; signing an admitted key is
constant-time for secret contents at fixed public lengths under the pointer-verified built-in
OpenSSL default-provider dependency. The implementation shipped on 2026-08-30; the exact surface, formats,
bounds, secret cleanup, error precedence, ownership, ABI, timing boundary, and closure matrix are
`impl/std-design/crypto.md`.
`std.cli`: an explicit flag-registration builder (`cli.command`/`c.flag_bool`/`flag_str`/`flag_i64`/`flag_f64`/
`c.parse -> Result<parsed, Error>`/`p.get_*`/`c.usage`) parsing `main(args: array<str>)`'s
`array<str>` or a borrowed `slice<str>` of arguments. Both carriers are call-scoped
borrows; parsed owns independent name/value copies and may outlive argv and its
text backing. The selected span's first element is skipped; empty/one-element
spans parse only defaults. Fixed arrays use explicit `[..]`; slices add no argv
allocation. Slice bounds precede parsing, and no ambient argv is read.
Lookups are **total** after a successful `parse` (every
flag has a value or its default, like `json.decode`), but the lookup itself is checked at
**runtime**, not compile time: a `get_*` call for an unregistered name or the wrong type aborts at
runtime (Align has no comptime evaluator to statically validate against the builder's registered
flags); input errors surface from `parse` as `Error.Invalid`. A v1 provisional pending derive — a
future declarative flag-spec can move `get_*` validation to compile time. (`draft.md` §18.2, M10.)
`flag_f64`/`get_f64` use exact binary64 defaults/results. Parse first rejects
all nonfinite registered defaults, then accepts complete ASCII JSON-number argv
tokens with nearest/ties-to-even conversion, rejecting malformed/nonfinite or
overflowing values. Signed zero, subnormals and underflow are valid.
`p.occurrences(name: str) -> i64` counts explicit occurrences across every kind
and spelling; defaults count zero, empty values count one, separate value tokens
are consumed verbatim, and last-value-wins remains. Unknown names and wrong-kind
getters abort; scalar observations borrow synchronously and allocate nothing.
[Plan181](impl/181-cli-float-occurrences.md) owns exact grammar and closure.

`std.log` is the implemented explicit level-gated line sink. `log.level` is the Copy closed
order `Debug < Info < Warn < Error < Off`; `log.new(writer, minimum) -> log.logger` consumes the
writer into one nominal Move owner while preserving its exact descriptor provenance and region. An
owning writer still closes its fd, a static standard-stream writer still borrows its process fd,
and a connection-derived logger cannot outlive its `tcp_conn`. A bound logger exposes
`enabled(level) -> bool`, `line(level, str|string|builder) -> ()`, and
`flush() -> Result<(), Error>`. Arguments are eager, so
an `enabled` guard is the explicit way to skip template/builder construction. Enabled records use
the exact prefixes `[DEBUG] ` / `[INFO] ` / `[WARN] ` / `[ERROR] `, escape backslash, LF, and CR as
`\\`, `\n`, and `\r`, retain every other UTF-8 byte, and end with one LF. The allocation-free
O(n) scan makes no atomicity, durability, terminal-safety, or cross-logger ordering promise.
The first writer failure is retained: `line` stops and returns Unit, later lines are suppressed,
and `flush` exposes that first failure through the fixed std `Error` mapping without another write.
Logger Drop delegates to the writer's best-effort flush/close-if-owned cleanup. There is no global
logger, hidden clock or source metadata, structured-field/JSON mode, file constructor, dynamic level setter, async queue,
fatal action, variadic formatter, or new `write_hex`; ordinary templates and builders are the one
formatting path. The exact ledger is `docs/impl/std-design/log.md`. (`draft.md` §18.2.)

`std.regex` is an explicitly compiled library facility: `regex.compile(pattern: str) ->
Result<regex, Error>` creates an owned Move handle; `re.is_match(text)`, `re.find(text)`, and
`re.find_at(text, start)` borrow it. `find`/`find_at` return `Option<regex_match>`, where the builtin
Copy struct `regex_match { start: i64, end: i64 }` stores half-open UTF-8 byte offsets at character
boundaries. Invalid syntax/resource limits are `Error.Invalid`; an invalid `find_at` boundary is a
programmer error and aborts. The engine guarantees automata-style predictable matching and excludes
look-around/backreferences. No regex literal or implicit cache is part of the language. (`draft.md`
§18.2.)

`std.xml` consumes one owned UTF-8 `string` into a Move `xml.reader` after validating the complete
document. Its cursor yields `Option<xml.event>` with exact `Start`/`End`/`Text` order; lexical names
are zero-copy current-reader views, while decoded/normalized attribute values and text are fresh
owned strings. The XML 1.0 profile accepts comments, CDATA, predefined/numeric references, and
Unicode XML names, with depth and per-element attribute limits of 256. It rejects every
DOCTYPE and DTD markup declaration, custom/external entity, and processing instruction before publication, so
XXE and exponential entity expansion cannot be represented. Namespaces remain lexical and are not
expanded or binding-validated. Malformed/unsupported input is `Error.Invalid`; valid readers reach
only events and repeated `None` at EOF. The exact contract is `docs/impl/std-design/xml.md`.
(`draft.md` §18.2.)

## In-Language Tests

A private top-level `test` declaration carries one ordinary string name and one block. Only the
item-position lookahead `test` followed by a string commits to this declaration; `test {}` and
`pub test {}` remain keyword-less types, while `pub test "..." {}` rejects. A test creates no
callable or exported name. Its body is checked as a compiler-private
`fn() -> Result<(), core.Error>` with one documented implicit `Ok(())` after a Unit fallthrough;
ordinary `?`, Err, cleanup, and hard-error behavior are unchanged. Names are bounded, control-free,
excluding exactly U+0000..U+001F and U+007F..U+009F, and unique per module. Canonical ids are
`<module>::<name>`; the entry uses its declared module path, or `main` only when no module is
declared. Discovery is limited to the explicit entry/import closure in deterministic
dependency-first, then declaration order. If the entry omits its module declaration while an
imported source explicitly declares `module main`, loading rejects before catalog construction;
explicit entry paths retain the ordinary duplicate-module rule.

With `import core.test`, `test.expect(bool)` and `test.expect_eq(left, right)` are standalone
test-body assertions. Equality reuses the language's existing `==` rule, requires its result to be
exact `bool`, and uses left-to-right eager evaluation. Vector/mask equality therefore rejects
instead of acquiring an implicit all-lanes reduction. Failure reports the canonical id and
one-based call location, then returns `Error.Invalid` through the test cleanup edge; no operand
reflection or formatting is added. A final syntactic block-tail assertion is consumed as the final
statement only at root test completion or structural statement placement; every Value edge rejects,
even when its consumer expects Unit.

`alignc test` links the closure once and launches that immutable test artifact in a fresh process
group per test, sequentially. A compiler-private completion record distinguishes normal Ok/Err
return from exit, exec, abort, and crash. Each row has bounded time from pre-spawn through launch,
execution, group signalling, capture drain, and direct-child reap plus bounded per-stream capture;
pre-ack timeout/output is infrastructure failure. Parent control and capture receives are
nonblocking. One native suite cwd is snapshotted after CLI validation and installed for every row;
the child receives exactly fd 0 `/dev/null`, fd 1/2 capture, and fd 3 control, with every fd 4 and
above closed. Every verified terminal path signals the pinned group and then the still-unreaped
direct PID before reap. SIGHUP, SIGINT, SIGQUIT, and SIGTERM receive bounded cleanup. Passing
output is suppressed, while failure replays only the bounded stdout/stderr for that test, so a fully
passing suite always has one summary line. No user `main` is required or automatically invoked. Production
commands complete and freeze the ordinary-source prefix before forming a separate test overlay for
roots and every generated helper, monomorph, type, descriptor, and capability. They validate both
partitions but omit the overlay from production MIR, interfaces, links, and artifacts;
`explain-opt` also omits it from located MIR/remarks. Database Query/command constructors remain
ordinary named top-level descriptor functions and are therefore prefix-owned; tests reuse their
prepared metadata offline, and `db prepare` needs no test mode. The generated harness alone owns
literal `main`; every permitted source-main ABI is encoded as an ordinary internal function without
its production wrapper. Four exact compiler-private runtime functions own launch receive, fd
close-on-exec, acknowledgement, and completion encoding/send. Production prefix selection covers
one-shot/watch, whole/per-unit, ThinLTO, and PGO routes, while each accepted test option has one
fixed terminal consumer. The signal controller remains installed through
summary publication. One lock-free permit prevents a new raw output syscall after a graceful signal
is selected, and each handler preserves the interrupted thread's exact `errno`; the final blocked
recheck uses raw `_exit(128 + signal)`, so the four handled signals
produce numeric statuses 129/130/131/143 (`WIFEXITED`, not `WIFSIGNALED`). Production codegen/cache
identity is the complete span-erased semantic projection; current spans and located output may
shift after an earlier test edit. Structurally ordered expression-ownership facts and semantic
descriptor fields remain in that identity even though their diagnostic spans do not. Test
compilation has a separate versioned cache domain. The
complete grammar, bounds, wire bytes, error precedence, CLI
options, ownership, build-stage cleanup before runner entry, reporting, and
acceptance matrix are in `docs/impl/core-design/test.md`.

Before test cache lookup, native-capability collection, or artifact allocation, the validated
catalog-root call graph rejects every reachable `process.command`, including direct, imported,
function-value, lifted, and concrete-generic routes. An unreachable production helper remains
valid and may remain inert in a frozen-prefix test object; the first capability adds no dynamic
command supervisor.
`process.spawn`, `process.exec`, `process.exit`, and `process.abort` retain their settled row-group
behavior. `align-repl` parses the contextual declaration but rejects an entire submitted entry
containing one before replacement resolution or session mutation; tests run through `alignc test`.

## Packages

`pkg.s3` prepares a signed S3 request through
`request(...) -> Result<http_request, Error>` using explicit credentials, origin,
region, method, unencoded path, query/header fields, body and Unix nanoseconds.
The exact borrowed `Credentials`, `Endpoint` and `Field` records, validation,
signature bytes and ownership are in `impl/pkg-design/s3.md`. The result owns all
request data and uses the caller's ordinary HTTP client. The capability also
preserves explicit body presence in HTTP:
`.body(empty)` and `post(url, empty)` emit `Content-Length: 0`; unset bodies omit it.
No ambient authentication, clock, endpoint discovery or package retry is added.
The separately designed `presign(...) -> Result<PresignedRequest, Error>`
returns owned method/URL/required headers and takes explicit `expires_seconds`
(1–604800). Its query authentication uses an unsigned body. Exact Move records,
validation and wire rules are in `impl/pkg-design/s3-presign.md`; the accepted capability is implemented.

The implemented first-party packages in this repository are exactly nine vendorable subtrees:

```text
pkg.web            // the zero-copy REST framework (routing included; no separate pkg.router)
pkg.db             // common driver surface: db.value, db.row, db.Driver, db.Error
pkg.db.sqlite      // driver submodule
pkg.db.postgres    // driver submodule
pkg.db.pool        // explicit fixed-capacity connection pool
pkg.frame          // bounded stable inner equi-join over typed codec columns
pkg.auth           // HS256, bounded Argon2id PHC, and opaque session tokens
pkg.kv             // synchronous plaintext RESP2 GET/SET/DEL client
pkg.csv            // typed in-memory CSV direct-to-SoA decoder
pkg.ws             // RFC 6455 server routes over pkg.web HTTP Upgrade
pkg.template       // explicit HTML builder with default escaping
pkg.s3             // explicit S3 SigV4 signed HTTP request preparation
```

`pkg.kv` is one vendorable subtree with root `pkg.kv` and private implementation module
`pkg.kv.internal.resource`.
`pkg.csv` is one vendorable subtree with root `pkg.csv` and empty compiler-private descriptor
module `pkg.csv.internal.descriptor`.
`pkg.ws` is one vendorable subtree with root `pkg.ws`; it composes the public `pkg.web` boundary.

`pkg/db` is one subtree with four public module boundaries, not four independently versioned
packages. Further drivers (`pkg.db.mysql`, `pkg.db.odbc`, `pkg.db.duckdb`) and every ecosystem
package are ordinary third-party `pkg` subtrees under the same two path rules; the language reserves
no names for them. Not part of the language core. (`draft.md` §18.3.)

`pkg.frame` v1 defines `RowPair { left: i64, right: i64 }`, tag-only
`JoinError { InvalidLimit, LimitExceeded }`, and `inner_join_i64` / `inner_join_str`. Each function
takes exact typed codec columns plus a required nonnegative `max_pairs`, then returns an owned
`array<RowPair>` in left-row-major and ascending-right-ordinal order. Duplicate keys produce the
stable Cartesian product; the right input is always the hash-build side. A negative bound returns
`InvalidLimit` before input access. An unrepresentable right-build index or the first pair beyond
the inclusive caller, i64-length, or target-byte bound returns `LimitExceeded` without output. OOM aborts. Inputs are borrowed only
for the call, strings compare as exact validated bytes, and the result retains only source
ordinals. There is no Frame wrapper, schema/query DSL, materialization, adaptive side choice,
nullable/composite/bool/f64 key, outer join, parallelism, or spill. Exact contract:
`impl/pkg-design/frame.md`.

`pkg.auth` v1 is ordinary source composition with no new compiler or native ABI. It defines
`Argon2Policy { m_cost, t_cost, parallelism }`; `encode_hs256(claims_json, key)`;
`verify_hs256(token, key, now_ns)`; `password_hash(password, policy)`;
`password_verify(password, phc, maximum)`; and `session_token()`. Keys are at least 32 bytes.
JWT claims are bounded strict RFC 8259 unique-key JSON objects. `json.doc`
rejects raw C0 string bytes and leading zeros. Verification authenticates the original compact
input before JSON parsing, pins HS256, and checks optional integer-form `exp`/`nbf` seconds against
the required nonnegative caller-supplied Unix nanoseconds. Password hashes use a fresh 16-byte salt,
a fixed 32-byte Argon2id v19 tag, canonical PHC text, and caller-explicit work parameters/verify
ceilings; native Argon2 provider/context/output-reserve failure is `Error.Code(0)` and derive
rejection is `Error.Invalid`. Session tokens are exactly 32 CSPRNG bytes encoded as 43 unpadded
base64url characters.
All operations are Impure, retain no input, read no clock or configuration, and inherit ordinary
non-zeroizing string/buffer Drop. Any import retains the module-wide complete capability set and
libcrypto, including session-only use. Exact errors, bounds, formats, precedence, and non-goals:
`impl/pkg-design/auth.md`.

The implemented `pkg.kv` v1 follows its accepted design with this exact root public surface:

```text
pkg.kv.client  // opaque Move resource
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

No argument has a default. `connect` validates before side effects, in order: a nonempty host
without U+0000, port `1..=65535`, connect and I/O timeouts each in `1..=86400000000000` ns, and a
response cap in `0..=536870912`. The cap is inclusive for a GET/error payload; non-error control
lines have a separate 64-byte cap. Each key/value length is `0..=536870912` bytes.
`Some(expires_in_ns)` is `1..=i64::MAX` and emits checked
`PX ceil(ns / 1000000)`; `None` is persistent SET and removes an existing TTL. The endpoint,
per-address connect timeout, per-read/write I/O timeout, cap, SET condition, and expiry are all
explicit. Connect timeout records a fresh monotonic start and positive budget for each post-DNS
usable address rather than covering DNS or the complete list; it forms no overflowable absolute
deadline. Its shared prerequisite checks nonblocking installation and blocking restoration, closes
and advances on failure, rounds a positive `poll` remainder up to milliseconds, rechecks early zero
returns, and lets immediate/readiness results win. Usable addresses are attempted in resolver
order only after successful resolution. A nonzero `getaddrinfo` result returns first:
`EAI_NONAME`/`EAI_NODATA` becomes `Io(core.Error.Invalid)`; every other EAI uses
`encoded := AL_CODE.saturating_add(eai.saturating_abs())` and becomes
`Io(core.Error.Code(encoded - AL_CODE))`. The connection output stays null, and no socket is
attempted. For a successful empty/all-skipped list,
the substrate returns `AL_INVALID` and package source returns `Io(core.Error.Invalid)`; otherwise
first success wins and all attempted failures return the last socket/connect/mode status. Either
receive- or send-timeout installation failure retires and closes the selected unpublished
connection and does not try another resolved address; a send failure may have changed receive before
close. A positive I/O timeout
rounds up to a normalized microsecond `timeval` and covers one blocking wait for progress rather
than the whole command; kernel scheduling may return later than either logical/option deadline.
The same conversion reaches `std.http` socket timeouts. `process.command` shares the poll conversion
and likewise uses monotonic start-plus-budget arithmetic for the complete positive-i64 range while
retaining its existing post-syscall timeout-wins order. Zero-timeout behavior is unchanged for every
consumer.

The package emits only typed canonical RESP2 GET, SET, and single-key DEL over plaintext TCP. GET
returns an owned optional string; SET maps `Always`/`IfAbsent`/`IfPresent` to no token/`NX`/`XX`
and reports whether the write applied; DEL accepts only integer value zero or one. Inputs are
call-bounded, one `borrow mut` excludes overlap, and Drop is the only public close. A complete
bounded grammar-valid Simple Error payload admits NUL/invalid UTF-8 but excludes CR/LF; CRLF is its
sole terminator. It or a fully consumed non-UTF-8 GET reply yields reusable UTF-8 `Server` or
non-UTF-8 `Decode` only after grammar/cap/framing/trailing validation; a Simple Error CR/LF violation
is `Protocol` and retires the client. Transport, oversized,
malformed/truncated/trailing, or initial-EOF failure retires the
client and later use is `Closed` without I/O. `ClientOptions`, `SetCondition`, and `SetOptions` are
Copy and Pure; `Error` is Move only because `Server` owns its string. All four operations are
Impure. A successful connect retains exactly four allocations: package state, TCP connection, and
non-owning reader and writer shells. Empty GET/`Server` strings use canonical `{null, 0}` without a
result buffer; nonempty results own one. `Invalid` precedes I/O, and cleanup never replaces a
selected terminal package error. A malformed private resource record is not a `Closed` producer:
any public operation or Drop reaches the explicit existing `ProcessAbort` dependency before native
I/O or untrusted pointer access. The per-unit resource record pins `client`, empty type parameters,
arity zero, representation version one, `__align_resource_drop$pkg.kv$client`, and
`b"align-res-drop-1"`. Existing cache scope remains exact: any own-source byte edit misses its
frontend; a public interface edit misses transitive reverse dependencies, and
a private dependency-body edit rebuilds that dependency and relinks while unchanged consumer
frontend/objects hit; a semantic no-op may re-hit its structural object. There is no AUTH, TLS,
RESP3/HELLO negotiation, generic command/reply surface, pipeline, redirect, replay, reconnect, or hidden retry;
the client relies on the server's default RESP2 mode. One source-reachable runtime row is active:
`align_rt_tcp_conn_set_io_timeout: i32(ptr, i64)` for
checked receive/send timeout installation, reusing A04. It returns `AL_INVALID` for null then
out-of-range input before fd access. Every non-null compatible caller supplies one live, unfreed,
exclusively held connection with no live reader/writer shell derived from it and no other value
retaining one at entry, and excludes read/write/configuration/reader-or-writer construction/free/Drop
overlap. From pre-armed
option state `{R0,S0}` and requested `T`, receive failure leaves `{R0,S0}`, send failure leaves
`{T,S0}`, and success leaves `{T,T}`. The row never rolls back, closes, or consumes; either option
failure requires caller retirement, forbids later read/write/configuration/reader-or-writer
construction/retry, and requires one later free/Drop, while success preserves usability. A later
exclusive overwrite is compatible only after all success-derived shells and retaining values Drop.
The package uses a fresh unpublished connection before shell construction and closes
either failure. The compiler recognizes its fixed ABI symbol for typed extern compatibility,
collision, and reachability without adding a language/HIR/MIR operation. Ordinary
package source imports `std.process`, explicitly decodes native status zero as success, `1..=4` to
the four `core.Error` categories and `>=5` to `Code(status-5)`, and exhausts invalid-negative,
admitted-negative, zero, positive, and oversized reader counts against the raw buffer-view length
and pointer representation with checked i32 narrowing. Invalid-negative/oversized-positive abort
before reading that header. Negative/zero requires zero length and never
dereferences either empty pointer form; positive requires exact length and non-null pointer before
typed-slice construction. Every impossible status/count/view-length/view-pointer/output product calls the
existing `process.abort()` before parsing or publication, retaining keyed `ProcessAbort` in whole
and per-unit output. SIGPIPE safety then hardens the existing
connection-derived writer in place with `MSG_NOSIGNAL` or checked `SO_NOSIGPIPE`; both slice and
builder write overloads reach that path, file and standard-stream writers retain their existing
path, and no writer ABI identity/count changes. The
timeout substrate and writer hardening are separate prerequisite capabilities; the new row landed
with its package consumer. Exact accepted contract: `impl/pkg-design/kv.md`; its first
independent review found contract gaps, the fresh complete review found four remaining native/wire
boundary gaps, and the next complete review found two P3 consistency gaps in the timeout action
lists and malformed-state error partition. The following review found one remaining P2 in the
pre-existing-derived-shell entry state, and its repair review found one P3 in the recursively
reachable reader/writer/logger carrier owner graph. A fresh complete review accepted the fifth
repair with no P0–P3 finding; implementation then shipped the accepted package source and runtime
row together.

`pkg.unicode.version() -> str` returns static `"16.0.0"`.
`pkg.unicode.nfc(input: str) -> Result<string, Error>` explicitly normalizes UTF-8
with Unicode 16.0.0 NFC into an independent owned string. Input and its arena are
not retained; empty input allocates nothing. Scratch and output allocations are
fallible: unrepresentable extents return `Error.Invalid`, allocator refusal returns
`Error.Code(ENOMEM)`. Embedded NUL/noncharacters/unassigned scalars are accepted.
The Pure operation changes no implicit conversion, equality, ordering or locale
behavior. The canonical vendorable package and private bridge are specified in
`docs/impl/pkg-design/unicode.md`; Plan191 owns ABI, data identity and conformance.

The implemented `pkg.csv` v1 surface is:

```text
pkg.csv.Header { Present, Absent }
pkg.csv.LineEnding { CrLf, Lf }
pkg.csv.DecodeOptions { header: Header, line_ending: LineEnding, max_rows: i64 }
pkg.csv.Error { Invalid, LimitExceeded }
pkg.csv.decode<R: SoaPlain>(input: str, out: region, options: DecodeOptions)
  -> Result<soa<R>, Error>
```

There are no defaults. Expected result type supplies a record `R` from the complete existing
`SoaPlain` domain with no CSV-specific schema-count cap; explicit AoS record layout does not affect SoA columns. Absent headers
map an exact width by declaration order. Present headers are
nonempty and byte-unique, map every declared field exactly once by byte-exact name, and may contain
extra grammar-valid columns that are not converted. A schema wider than 1024 remains usable with an
absent header but cannot be fully covered by a present header within its physical-column cap. The caller explicitly selects CRLF or LF; mixed
or lone-CR separators are invalid. One leading UTF-8 BOM is stripped. RFC 4180 quoting admits
doubled quotes and quoted line breaks; spaces, NUL, and UTF-8 remain data. Selected scalar cells use
fixed full-cell lexical grammars, and only `str` admits empty text.

`max_rows` is inclusive and nonnegative. Invalid options, grammar, header identity, row width, or
selected conversion is `Invalid`; the 1025th physical header column, first complete otherwise-valid row past
the bound, or unrepresentable exact layout is `LimitExceeded`. OOM and impossible private states
abort. The raw ABI first validates complete UTF-8 and returns private `-1` for invalid bytes. An
allocation-free first decode pass validates the complete successful document. Zero rows return
canonical `{null, 0}` without allocation; only a nonempty second decode pass makes one exact arena
allocation and fills SoA columns directly. Clean strings borrow input spans, while
only doubled-quote strings are normalized into the output block. Primitive-only results retain
`out`; string-bearing results retain `input` and `out`. An implicit borrow of an unbound owned
`string` input retains its existing synthetic owner at `Frame` through value-carrying control and
cannot escape that frame. Error does not advance the arena. Checked record formation proves
compiler descriptor-name uniqueness; runtime descriptor validation is one record/name-hash pass,
retains the pinned value in `CsvField.name_hash`, and is not an uncapped pairwise name scan.

The decoder remains Pure for sequential use. Its explicit destination `region` is non-Send, so a
`spawn` or `par_map` worker cannot receive `out` directly or through a nested captured function
value. The compiler follows callable environments and helper transfer summaries and rejects before
worker publication, MIR, generated identity, runtime call, or allocation.

Implementation activates canonical package admission, checked `CsvDecode` HIR/MIR, and reserved
keyed ABI shape A123 atomically. Abstract generic checking uses a discarded parameter-shaped HIR
form; only a concretely rechecked monomorph reaches emitted HIR/MIR. This accepted design changes no
shipped inventory. Streaming,
encoding, files, dialect inference, dynamic/owned rows, nullable columns, and recovery remain
outside v1. Exact contract and closure matrix: `impl/pkg-design/csv.md`.

The implemented `pkg.ws` v1 adds one RFC 6455 GET Upgrade route to the existing
`pkg.web` route table. Its public operations are `route(pattern, protocols, pump)`, bounded
`receive(borrow mut http_upgrade, max_message_bytes)`, borrowed `send_text` / `send_binary`, and a
consuming `close(http_upgrade, code, reason, timeout_ns)`. Receive returns
`Message { Text(string), Binary(array<u8>), Close(Close) }`, where Close contains optional i64 code
and owned UTF-8 reason. There are no defaults.

Routing, middleware, request views, 404/405 behavior, explicit workers, and `SO_REUSEPORT` remain
`pkg.web` ownership. A Pure package validator checks protocol configuration during pre-bind route
validation. The package validates the RFC token/key/version handshake, chooses the first
server-order offered subprotocol, and keeps its fixed accept SHA-1 helper private. HTTP/1.0 or a
request with parser residual bytes takes the ordinary 400 path before accept calculation, and the
checked transfer repeats those facts plus complete response-header syntax before any write. The
transfer computes checked exact wire-head length and allocates one exact head plus its handle shell
before fd move, counting their overlap with the still-live builder. Detectable malformed native
header/readiness context/view shapes hard-abort before reference/slice formation and invalid token
bytes before scanning; neither maps to ordinary zero/false. The
protocol-neutral `http_upgrade` Move handle is published only after a checked, fully written
HTTP/1.1 101 while the spent request context stays alive for pump views. It admits local and
by-value/borrow/borrow-mut parameter use plus one unnested same-frame Result Ok local from the
constructor or `map_err`; no user return, other tag, aggregate/collection/box, global/out/extern,
capture/task, or parallel carrier is admitted. Canonical type-record-v3 tags are 71/47. Exact read,
write-all, one strict positive cumulative monotonic deadline, shutdown, and Drop own one fd and
sticky builtin error. The deadline
does not reset per call, partial transfer, or frame. Spent read/write/deadline return Invalid with no
mutation, clock, or I/O, while repeated shutdown is idempotent; caller-invalid arguments win first.
Linux writes use `MSG_NOSIGNAL`; macOS/iOS accepts a socket into an HTTP request context only after
checked `SO_NOSIGPIPE`, closing once and returning the mapped accept error on failure.

Client frames must be masked, extension-free, minimally length-encoded, and structurally valid.
Receive assembles fragments under an explicit inclusive 512 MiB ceiling and fixed 1 MiB per-call
masked-header/control-payload source-work allowance, answers Ping, consumes Pong, validates complete
Text/Close UTF-8, and returns owned complete messages. Protocol/text/either-limit failure sends
1002/1007/1009 when transport permits. Peer Close is echoed except that client-only code 1010 gets
an empty acknowledgment while its original value is returned. The exact 64-bit producer-requested
live-heap ceiling for scratch, shells, simultaneous growth, and Text staging/result is 1073774720
bytes, excluding allocator metadata. Server sends copy a
payload up to 16384 bytes behind its header for one write and borrow a longer one without copying. A server Close uses one explicit cumulative deadline to complete the peer
handshake without Ping/data resetting its budget before closing TCP. Eleven active runtime keys reuse
existing ABI shapes and their empty curated LLVM function-attribute sets, leaving A124 unused; no
declaration-side `nounwind` or shared shape fingerprint change is added.
Exact contract: `impl/pkg-design/ws.md`.

The implemented `pkg.template` v1 is one opaque Move HTML text builder:

```text
pkg.template.html_builder
pkg.template.html() -> html_builder
pkg.template.write(borrow mut output: html_builder, value: str)
pkg.template.raw(borrow mut output: html_builder, value: str)
pkg.template.to_string(output: html_builder) -> string
```

Ordinary `write` escapes exactly `& < > " '` with the shared `encoding.html_escape` entity table
and copies all other valid UTF-8 bytes. It is safe for element text and complete already-quoted
attribute contents, not for unquoted attributes, URL/event/CSS/JavaScript semantics, comments, or
constructed names. `raw` is the sole public unescaped append and marks the explicit trust boundary.
The resource exposes neither its ordinary builder nor a partial view. Append operations retain no
input and allocate no temporary string. `to_string` is the only finisher and transfers the payload
without copying; unfinished recursive Drop frees it exactly once, including through source-formed
fixed arrays of Move records. The exact-compatible native boundary requires a live exclusively
accessed constructor-owned shell, a disjoint allocator-compatible payload, and valid UTF-8; it
checks detectable state, input UTF-8, and aliasing before mutation. There is no recoverable error channel.
Plain language `template "..."` remains the sole scalar formatter and is unchanged. The implemented
package requires only one syntax prerequisite: `template` is contextual as a noninitial segment
after `.` in module/import/type/value paths, while expression-head `template` plus a string retains
its existing meaning and bare/other keyword identifiers remain rejected. Generic interface and
monomorphization paths retain the resource and operation identity. The implementation activates
five keyed rows using A47/A73/A83/A62, for
347 keyed, 365 base, 372 allocation-probe, 369 parallel-probe, and 376 maximum records while A124
remains unused. Exact contract and closure matrix:
`impl/pkg-design/template.md`.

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
[OS memory observation](impl/101-os-memory-observation-plan.md).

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
[host observation](impl/42-host-observation-plan.md).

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
and closure are in [ordinary directory operations](impl/43-ordinary-directory-plan.md).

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
in [plan 162](impl/162-retained-directory-available-space.md).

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
[the retained byte-tree ledger](impl/45-retained-byte-tree-plan.md).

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

Integer `as` warnings use finalized expression-local known bits: suppress only
when the entire source interval fits the target. Unknown facts keep the warning;
execution semantics do not change (plan 65, K).
