# Align Design Notes

Unix streams share TCP’s fd-based reader and writer. Distinct Move handles keep IP address operations out of Unix code. A socket name can be replaced while a listener remains open, so Drop closes only the descriptor. The application decides when it still owns the directory entry and may remove it.

An HTTPS client with explicit credentials binds the parsed trust roots, optional client identity and the connection pool to one origin. This lets two clients use different roots in the same process. Offline CRLs require a fresh connection so an idle TLS session cannot extend a past verification decision. A client that selects session resumption consumes each issuance once and carries the original certificate bounds through successive tickets. [HTTPS client contract](impl/269-private-http-client-tls.md), [session resumption](impl/270-http-session-resumption.md)

HTTP/2 is an explicit client operation. Selecting the protocol at the call keeps the
wire format predictable, leaves HTTP/1.1 pooling intact and makes ALPN failure visible.
A whole response belongs to one call. A multiplexed request set owns one fresh connection.
Pulling one event into caller storage lets a program process interleaved responses with
a single buffer. Closing admission before the first read bounds both the number of live
streams and the space for persistent header views. [Stream ownership](impl/284-http2-streams.md)
[HTTP/2 client](impl/279-http2-client.md)

A datagram carries its sender as an ordinary Move record. Owning the numeric host lets callers keep a peer after another receive or after closing the socket. Looking up the bound port on the same handle removes the race between probing a free port and opening the listener.

Literal text splitting materializes an independently owned array of borrowed views. Keeping the field headers separate from the input buffer allows fields to survive array replacement while retaining the input's UTF-8 validation and lifetime. An empty separator splits on Unicode scalar boundaries so every field is valid text.

A nonblocking HTTP peer EOF probe reports the narrow TCP receive observation.
Orderly close and send-half-close share EOF; queued bytes can hide it, and no
probe guarantees future response success. One per-call nonblocking peek avoids
connection-global mode changes, waits and EINTR loops while preserving request
bytes and ownership. The caller chooses cancellation boundaries and cleanup.
[Plan243](impl/243-peer-eof-observation.md) owns this bounded observation.

Bounded ordinary HTTP responses retain the shared HEAD/framing serializer and
consume both owners only after all arguments complete. A single explicit positive
budget covers the complete response and safe connection reuse; progress never
restarts it. Checked Darwin mode restoration is part of success, so a partially
written or uncertain-mode socket cannot enter the keep-alive pool. The existing
staged consuming-argument machinery covers early exits without a second ownership
model. [Plan241](impl/241-bounded-http-responses.md) owns the contract.

Function boundaries make view mutation explicit. A value slice parameter or
captured view is read-only; a helper that writes uses `borrow mut` or `out`.
Ordinary returned views are read-only too. This rule removes the need to prove
correlations between callback identity, descriptor choice and write permission.
It does not remove lifetime, alias, evaluation-order or validated-byte checks.
Owned values keep their own storage authority, and descriptor-local restrictions
do not downgrade a caller's retained writable alias.

The consumer comparison in [plan 240](impl/240-call-boundary-view-authority.md)
requires no rewrite of the inspected LLM, media or voice modules. Their writers
already use explicit mutable parameters. LLM's repeated row copy does require
stable disjoint-buffer identities across loop joins, so the implementation keeps
that precision. Reacquiring every view inside the loop would add work to the
source without clarifying its ownership.

Whole-input decompression must not silently accept a valid prefix and discard later bytes.
`std.compress` therefore concatenates every gzip member or current ordinary/skippable zstd frame,
validates later checksums and suffixes, and publishes owned output only after complete success.
An inclusive aggregate payload cap needs a one-byte scratch probe at the limit so metadata and
empty frames can finish without permitting additional payload. Explicit zstd magic admission
keeps format support independent of native legacy build flags. The cap is not an RSS promise.
[Plan 124](impl/124-complete-decompression.md) records the exact boundary.

Elementary float functions preserve operation identity without inventing a
repository-owned math library. `exp`, `exp2`, `log`, `log2`, and `log10` lower
to LLVM scalar or vector intrinsics; explicit vectors are lane-wise at the
Align boundary. Target libraries and LLVM may produce different last bits or
scalarize a vector intrinsic, and Align makes neither a ULP nor a cross-target
bit-identity promise. That variability is not hidden: optimized IR is the exact
pre-instruction-selection shape, and `explain-opt` accounts for operations that
were eliminated or merged, retained vector form, and scalarization at that
stage. Default output emphasizes actionable retained and scalarized rows;
verbose output also shows eliminated-or-merged rows. A retained operation with
no provider warns that instruction selection may still scalarize it; emitted-
object disassembly is the authority for final machine SIMD.
This keeps source portable while leaving target math engines responsible for
their implementations. [Plan 75](impl/75-portable-math-plan.md) owns the exact
surface, special values and inspection contract.

Cancellation-sensitive `expm1` and `log1p` preserve their own operation identity;
rewriting them as `exp(x)-1` or `log(1+x)` would lose small inputs before the
final result. Width-exact system libm supplies both methods on supported targets.
LLVM22 has no corresponding vector intrinsic, so explicit vectors use visible
lane-wise scalar calls. E1 retains its existing vector-intrinsic contract;
shipping this useful pair does not require every reserved E2 operation or a new
SIMD provider. Native effects must not be erased by invented LLVM attributes,
and fixed math symbols cannot be replaced by user exports.
[Plan234](impl/234-cancellation-sensitive-math.md) owns this capability.

[Plan235](impl/235-trigonometric-math.md) adds the useful sin/cos/atan2 subset
without requiring the complete reserved E4 family. Existing LLVM vector
intrinsics preserve operation identity and target argument reduction; atan2
cannot be replaced by dividing first. Native identity ownership includes the
paired sin/cos helper selected by the target. Independently checked numeric
samples qualify implementations without promising identical consumer bits
across platforms. No new provider, ownership or error model is introduced.

Floating-point relaxation is a visible lexical value scope, not an ambient build mode or a family
of fast reducer names. `float(reassoc) {}` and `float(contract) {}` name exactly the two guarantees
the programmer may relinquish. They compose independently, nest by union, and never add flags to a
callee's operations. Every named or lambda body starts strict and requires its own scope. They are
permission regions rather than optimizer barriers for reassociation: separately permitted
operations may compose after inlining. Contraction is deliberately different because LLVM's raw
flag is consumer-controlled: Align emits explicit FMA only after both MIR-visible source operations
are authenticated, and never emits raw `contract`. This keeps strict
reproducibility as the default while making the cost
model selectable at the arithmetic use site. NaN and infinity remain values: Align deliberately
offers no `nnan`, `ninf`, or bundled `fast` spelling that could turn them into poison. The mode
survives lifted lambdas; generic and interface-carried concrete body source re-derives it, so separate
compilation cannot silently change semantics. [Plan 77](impl/77-float-relaxation-scope-plan.md)
owns the exact contract.

Nameable fixed arrays use `[T; N]`, the type-level form of the existing inline
literal. The same type is valid in every annotation position, so a record field
is ordinary composition rather than a field-only storage exception. Its elements
remain inline, its Copy/Move classification derives from `T`, and a selected
field place supplies stable storage for indexing, slicing and mutation without a
header or allocation. Length is a literal u32 in the type, not a const-generic
expression. Existing element exclusions remain singular. [Plan 73](impl/73-fixed-array-field-plan.md)
owns the exact contract and implementation closure.

[Plan232](impl/232-indexed-fixed-field-values.md) composes an existing indexed
fixed-field Copy value with an ordinary fixed index. Snapshotting the complete
independent field before the inner index gives the explicit-binding behavior,
including original values when that index replaces the parent. It retains no
parent address or view authority; chained record fields follow the same path.
The complete field must contain only independent data, not merely have a scalar
selected result. Indexed slices retain parent storage and remain a separate
permission/lifetime capability; this value composition does not supply it.

Exact string dispatch belongs to the existing value-pattern family. A
`match` over `str` or `string` evaluates and borrows its scrutinee once, requires
the `_` that an infinite domain cannot enumerate, rejects duplicate decoded
literals, and has no lexical-range form. MIR owns one exact literal-to-target
dispatch; LLVM lowers four or more cases through byte length and deterministic
in-bounds discriminator bytes, with at most one full equality comparison on any
path. This preserves the `match` = alternatives / `if` = conditions boundary
without a hash contract, hidden copy, or pattern-specific allocation. [Plan
72](impl/72-string-literal-match-plan.md) owns the exact records and closure.

Checked `str.parse_i64()` makes decimal conversion independent of JSON and
private parsers. Whole-input ASCII grammar, explicit trimming and one Invalid
error keep protocol/CLI parsing deterministic. Checked conversion preserves the
ordinary wrapping arithmetic rule: conversion rejects unrepresentable text.
Borrowing bytes and returning a scalar avoids hidden allocation or retained views.

Environment lookup composes the existing error and optional models:
`Result<Option<string>, Error>` distinguishes an unset variable from native
bytes that cannot form text. Invalid UTF-8 is `Error.Invalid`; returning None
or replacing bytes would hide the failure. A fresh owned copy remains valid
after sequential environment mutation. [Plan 120](impl/120-environment-text-admission.md)
owns the native admission and nested-result closure.

UTF-8 byte offsets can be queried with `str.is_char_boundary(i64)` before slicing.
The total predicate shares MIR boundary logic with ordinary slicing, while
slicing retains its terminal failure contract. Prefix/suffix comparison already
needs no interior substring. This adds no second string-slicing or error model;
[plan 66](impl/66-array-prefix-and-text-boundary-plan.md) owns the closure.

[Plan196](impl/196-indexed-array-field-length.md) admits the scalar observation
`rows[index].values.len()` without exposing the owned array field as a value or
view. It reuses the existing reserved, bounds-checked element place and reads
only its length. Ordinary call-boundary view authority is supplied by Plan240; a scalar observation needs neither a second borrow
model nor a new lifetime summary.
[Plan205](impl/205-indexed-array-field-copy-reads.md) extends the same reserved
place to `rows[row].values[index]` when the selected element belongs to the
closed independent-Copy graph. Both bounds and the complete parent lifetime
remain explicit compiler obligations. A copied record containing no view or
owner needs no retained-view permission. Chained record-field spelling normalizes
to that same complete Copy read followed by an ordinary local projection; it
does not expose an intermediate array header. Ordinary array-header reads remain
excluded. The source checker and producer share one type authority.
[Plan242](impl/242-indexed-field-views.md) adds the explicit range consumer
`rows[row].path.values[start..end]`. It retains an address into an independent
fixed/dynamic field and carries the parent plus selected backing through bounds,
returns and retained uses. Plan240 keeps that slice read-only at ordinary call
boundaries. This preserves the distinction between an explicit view and Plan232's
complete fixed-field Copy snapshot. Inline Copy replacement updates the existing
address; owned backing retirement invalidates the view. UTF-8 validation is a
separate observation that expires on byte writes even when the address survives.

The [R77–R83 composition batch](impl/56-r77-r83-composition-plan.md) separates
initialized reads, ownership, storage generations and contained-view lifetimes.
A shared source need not taint an independently owned result; a fresh outer
container must still retain its contained views. The implementation also admits
an indexed Move field at an explicit shared call-place, keeping the field in
caller-owned storage with no implicit copy or transfer. Dynamic slice/AoS views
use checked runtime indices; source-formed fixed `StructArray` places require an
integer-literal index. R82 composes the existing
shared namespace operation through admitted carriers. R78 is an explicit proposed
change to the closed enum-field exclusion, not an implementation regression; it
remains deferred because plan 23's reopening prerequisite is unmet. The other
six requests are implemented on the provider branch and share one acceptance
matrix; consumer adoption remains external.

The selected [R69–R76 batch](impl/54-r69-r76-prerequisite-batch-plan.md) closes
generic OS and byte-transform gaps while leaving traversal, permission policy,
supervision, redaction and Git framing in application Align code. Retained access
uses real native credentials and ACLs; a permission observation cannot reserve a
later action. Explicit followed metadata grants observation outside a retained
root without descriptor authority. Replacement decoding owns its output under
one exact Unicode partition; SHA-1 interoperates with an existing object format
through the settled EVP engine. Shared directory/cursor projections keep their
original collection owner. Real-ID/ACL self access is supported on Linux/macOS.
Strict relative access is Linux-supported; macOS explicitly refuses with
`Error.Code(ENOTSUP)` after input validation and before filesystem work. Native
qualification disproved the assumption that XNU's `AT_SYMLINK_NOFOLLOW_ANY`
rejects the final symlink itself. Preserve one final-link contract instead of
publishing a weaker macOS success path; a permission observation is still no
reservation for a later action. Useful macOS relative access remains deferred.

Bound owned `if` results reuse the existing branch-local transfer. Static may-moved
sets reject unsafe later reads, but cannot decide replacement cleanup at runtime:
the selected source is cleared before the old destination's ownership bit is tested.
This also preserves direct self-assignment without a separate lowering rule.

The `pkg.s3` boundary (`impl/pkg-design/s3.md`) assembles one signed
`http_request` from explicit inputs. Canonicalization and actual HTTP bytes stay
under one package operation, while existing client/response owners preserve
pooling and streaming composition. A second client or signing-key owner is
unnecessary. Explicit empty-body framing closes a general HTTP gap exposed by
S3 PUT: source `.body(empty)` means a present zero-byte body, so Content-Length
is zero. Unset bodies remain absent; this decision is independent of provider,
method or signature headers.

The separate presigning boundary (`impl/pkg-design/s3-presign.md`) returns an
owned method, URL and normalized required headers. Keeping those headers with
the URL makes non-URL request requirements inspectable and transferable without
retaining credentials or adding a transport wrapper. Its explicit duration is
relative to the supplied whole-second timestamp; it neither synthesizes an i64
nanosecond deadline nor promises access past credential or policy expiry. The
body is unsigned so the recipient can supply it later.

The named UTC wire-format family (`impl/std-design/time.md`) shares the existing signed-nanosecond
timeline and Error model. All five formatters are fallible under one representability rule:
flooring precision may move the lower endpoint outside i64. Rejecting before allocation keeps
every successful output parseable without clamping or introducing a second time type. Matching
bounded parsers are pure, allocation-free call borrows; path encoding preserves raw object-key
slashes and leaves URI canonicalization to the consumer.

## Why Align exists

People increasingly write and review code with AI assistance. Align uses a small set of source
forms and explicit resource operations so both can reason about the same program. Compiler
analysis and hardware execution constrain those forms alongside readability.

---

## The four-way alignment

A design must work for all four participants:

```text
Human     readable behavior and visible costs
AI        consistent syntax and limited equivalent forms
Compiler  explicit data flow, ownership and effects
Hardware  contiguous storage and data-parallel work
```

---

## The central observation

Compiler optimization depends on program structure. Developers still need to choose:

```text
allocation
cache locality
SIMD
branch prediction
parallelism
```

Align gives these choices direct source forms: arrays, SoA, pipelines, arenas and structured tasks.

---

## Less code

Removing boilerplate reduces the code that must be written and reviewed. Resource operations
and failure paths still need to be visible:

```text
allocation
errors
parallelism
unsafe operations
```

---

## Convergence over expressiveness

Equivalent programs should use similar structures across authors, tools and codebases. Align
limits alternate syntax and competing mechanisms to keep those structures recognizable.

---

## One way

Align uses:

```text
one error model
one optional model
one ownership model
one parallel model
```

This also applies to empty option lists. `[]` is not a second polymorphic "empty collection" type:
when a function or binding expects `slice<T>`, that context supplies `T` and the literal follows the
ordinary fixed-array-to-slice borrow path. With no expected element type it is rejected. The empty
case allocates nothing and needs no database- or package-specific compiler exception.

Multiple return values use an ordinary tuple `(T, U)`. The result can be bound and passed as
one value, and its ownership derives from its elements, as for a record. Use a named record for
a domain type and a tuple for an ad-hoc group of values.

`where` is the filtering operation: it keeps elements selected by a predicate or field selector,
as in `users.where(.active)`. The synonym `filter` was removed to keep one spelling.

---

## Compiler-friendly first

Language restrictions let the compiler infer the following without written lifetime annotations
or user-supplied alias proofs:

```text
contiguous memory
no alias
cold error path
arena lifetime
non-null values
```

---

## Hardware-friendly first

Data layout determines which bytes a program loads and how often it loads them. Align makes
these layout and traversal choices explicit:

```text
contiguous memory
SoA
hot/cold split
arena
chunk processing
```

### Why the default struct layout is unspecified (field reordering)

The compiler lays out ordinary record fields in descending alignment to reduce padding:
`{ a: i8, b: i64, c: i8 }` takes 16 bytes instead of the 24 required in declaration order.
Smaller records place more elements in each cache line. Safe field access uses names, so it does
not depend on physical order. Native interfaces that require a fixed representation use
`layout(C)`, which preserves declaration order and the target C ABI. A concrete C record may also hold an opaque `raw` field (plan137):
the existing native pointer representation needs neither an integer-address encoding
nor a new ownership model. Copying the record copies the pointer, with pointee
validity and lifetime still governed by explicit unsafe operations.
Plan138 adds the ARM64 record-value ABI for Request32's existing C signatures.
A pointer wrapper cannot substitute for a native API that takes or returns a
record value. Linux and Darwin therefore receive their exact aggregate rules,
including aligned caller copies and results, as one usable capability. The source
still has one C-record/value model; physical calling rules stay in LLVM lowering.
Plan139 completes Linux x86-64 through one typed MEMORY argument path for both
large records and exhausted register aggregates. Whole-aggregate rollback and
the hidden-result register budget belong to that same physical plan. Independent
aligned copies preserve the existing Copy contract without heap allocation.
Plan233 extends this same C representation to positive fixed arrays of numeric
C scalars. Inline elements need neither allocation nor new ownership. C storage
and all supported by-value ABIs ship together: SysV classifies each element's
occupied eightbyte and ARM counts homogeneous scalar leaves through arrays.
A raw-only exception would contradict the type's native representation promise.
Zero-length C arrays have no standard C member representation and remain excluded.
Bool/char FFI remains deferred.

---

## Memory model v2: one region lattice, explicit copies

(Design: `impl/08-memory-model-v2.md`. Decided as a whole before M6.)

Two principles guided these choices.

**One region lattice, not three point solutions.** Escape safety started as three unrelated
mechanisms (arena depth for `box`/`str`, a "local-backed" flag for slices, a region-0
restriction for struct `str` fields). They are unified into a single total order
`Static ⊐ Frame ⊐ Arena(1) ⊐ … ⊐ Arena(d)` with one rule — a value may only be stored or
returned where it outlives the destination. Regions stay **inferred** (no lifetime syntax,
ever); they are an analysis result, not a surface type. Restriction-as-information: one
lattice keeps the checker simple and preserves the optimizer's no-alias / contiguous /
arena-lifetime facts.

**Escape joins and cleanup joins are different facts.** A region join deliberately keeps the
shortest lifetime any path may produce; using that conservative result to choose `free` would lose
which path actually allocated the value. Every resource-owning slot therefore has a path-local
individual-vs-arena bit. Value-carrying `block` / `if` / `match` / `else` / `?` lower that bit beside
the value and select both on the same CFG edge. This keeps the one region lattice conservative for
safety while making cleanup exact, without visible lifetime or ownership-mode syntax.

**A Move call argument crosses an ownership boundary.** The callee has no caller-arena provenance,
so only a free-standing owned value can be transferred by value and dropped there. An arena-owned
value stays in its visible arena; code that only needs access passes a slice/view. Rejecting that
transfer keeps allocation and cleanup visible and avoids a hidden per-member ownership ABI.
Argument evaluation still belongs to the caller until the call is emitted, which requires
component-wise cleanup provenance for temporary aggregates when a later argument exits early.
The rule also covers synthesized calls. `Result.map_err` checks its Move error payload, while fused
pipeline functions reject Move source and result elements until MIR has explicit element
move-out/null and per-iteration cleanup. `map_err` carries the selected branch's runtime ownership
bit through its rebuilt result, retains a fresh receiver during mapper evaluation, and joins mapper
capture provenance into the result region. A materializing `scan` also rejects a Move accumulator
because it retains every intermediate value; `reduce` rejects one until its per-iteration transfer
and scanner error cleanup are explicit. Value-carrying scopes preserve the same exact transfer: a
Move value leaving a `task_group` forwards its tail local's runtime cleanup bit and clears the inner
source.

**Prefix states reuse complete Copy values.** `scan` admits existing Copy record inputs
and independent Copy record accumulators through the ordinary aggregate call and
AoS collector (Plan223). Complete-graph independence removes source/capture borrows
from element contents, while fresh result-header generations and allocation regions
remain tracked. Copy view-bearing scalar/sum outputs keep their existing lifetime
checks; Move accumulators still need a separate per-iteration ownership strategy.

**One aggregate, one allocation mode.** A bound aggregate has one path-local cleanup bit, so all of
its owned members are free-standing or all are arena-owned. A mixed aggregate is rejected instead
of leaking heap members or individually freeing arena storage. Borrowed members remain governed by
the region lattice and do not affect this allocation choice. Owned field and element assignments
must preserve the aggregate's mode. A one-owner aggregate can carry a path-dependent runtime mode,
but mutation is rejected when the joined mode is not definite. Move-struct construction retains
completed field owners until the complete value exists, including direct `let` initialization.

**Explicit `.clone()` over a hidden copy-on-escape.** A zero-copy decoded view that needs to
outlive its input is cloned *explicitly*; the compiler never inserts the copy silently. The
cache-friendly fast path — borrow the input bytes, process, discard — is identical either
way; the difference is only the rare escape, where a copy is physically unavoidable. Making
it explicit honors **Nothing hidden** (allocation is visible) and **Predictable performance**
(a small edit that starts escaping a value does not silently jump its cost class). This is the
hardware-aligned choice: the text clone explicitly allocates an independent owned string,
even when the call occurs inside an arena. (Convenience-first auto-copy was rejected for the same
reason exceptions and GC were — it hides cost.)
JSON follows the same boundary for escaped text: a clean token remains an input view, while a
selected escaped token is decoded once into the caller's visible arena. The result therefore
retains both input and arena provenance; a selected escape without an enclosing arena is an
explicit decode error. Ignored tokens are still validated without a hidden proportional buffer.

**Native state belongs behind one package-defined resource boundary.** A database connection,
compiled regular expression, socket, process, and compression context are the same language
problem: a native owner is Move, its safe operations borrow it, and its destructor must run
exactly once. Encoding each one as a new compiler-known type makes `std` privileged forever and
prevents ordinary `pkg` code from providing equally safe wrappers; exposing `raw` plus `close`
instead makes the safety invariant a caller convention. The common answer is a
package-defined opaque `resource` whose representation is accessible only to the declaring
module's unsafe descendant subtree. Its raw-only source hook is `pub` only inside the package's
`internal` boundary; the resource producer supplies a hidden linkable Drop thunk, so consumers
neither import the hook nor lose separate-compilation cleanup. The hook module need not import the
declaring root, so a driver submodule can construct the public root resource without a cycle or a
public raw constructor. `resource.borrow` is public and safe wherever the opaque type is visible
because it reveals only owner-tied provenance; construction/extraction/transfer of raw
representation remains subtree-privileged and unsafe. Shared `borrow` preserves Move ownership;
invalidating `borrow mut` also updates a writable Copy state aggregate in place. Parameter modes
remain part of function values,
and their inferred return provenance includes target-relative capture roots, so indirect calls
cannot erase the ownership ABI or lifetime roots. A recursively Move return also forwards its
path-selected cleanup bit; lifetime summaries cannot reconstruct ownership after a branch.
Inferred owner generations prevent a returned view from surviving
replacement, mutation, or Drop. Exclusivity is checked across every call argument, not only
parameters spelled `borrow`: a by-value Copy view/resource reference or view-bearing aggregate
rooted in the generation invalidated by a peer `borrow mut` is rejected before the callee can
receive a dangling view. This structural rule generalizes the existing Move/Drop and
borrow-liveness machinery without adding lifetime syntax, traits, reference types, or a second
ownership model. Replacement through `borrow mut` uses the ordinary old-value Drop plan before
storing a new value, while an unchanged pointee remains caller-owned. Raw ownership transfer is
limited to a standalone resource root, avoiding hidden per-field cleanup state.

For a mutable Copy view, the header and its backing allocation are distinct: rebinding the header
does not release the backing, while an element write updates that backing's shared content fact.
Old aliases retain their captured header and any element-owner roots not proved overwritten
by a whole-element store; transient rebind targets retain sources written through them;
unknown call effects keep the existing conservative invalidation.

Shared borrow also accepts stable Copy storage. Copy does not need borrow to preserve ownership,
but it needs the same explicit pointer-to-caller-storage mode when a large structural value or a
producer-generated typed callback must avoid a hidden by-value copy. This is one general ABI rule,
not a package exemption, and it still rejects temporaries.

**Direct owning fields use the existing move rule.** A complete direct field already has a
recursive layout and Drop plan, so extraction uses that plan's exact zero and forwards the
parent's cleanup bit. Arrays, nested records and tuples need no container-specific extraction
API or hidden clone. Projected storage distinguishes allocated generations that transfer from
inline backing that materializes elsewhere; sibling ownership remains independent. Binding
a returned record inside the projection lets `read()?.field` use the same transfer and
ordinary sibling cleanup, including on early exits. Plan192
completes this composition without widening field formation, deeper extraction or exclusive
partial-field borrowing.

**Exclusive owned projections remain restricted for 1.0.** The owner retained
R132's owned-subrecord and R142's matched owned-payload restrictions on
2026-10-25. A general `borrow mut` helper may replace its argument, even when
a motivating example only changes a scalar. R132 therefore needs replacement
and heap/arena cleanup to remain correct for the selected field and its siblings;
R142 additionally needs active-variant authority and exclusion of conflicting
parent replacement. These are separate design problems, not automatic benefits
of K1. Keep the existing admission rules and avoid making either capability a
1.0 implementation obligation. Future widening requires the evidence-driven
reopening protocol in [Plan23](impl/23-friction-ledger.md), followed by a complete
design without user-written lifetime or cleanup annotations.

**Owned array fields retain the existing indexed-store model.** An owned dynamic
array field already identifies its allocation and release owner. Plan194 composes
that evidence with the existing Copy-element store instead of introducing a numeric
exception or writable-view privilege. Destination lifetime follows the selected
backing, independently of sibling fields and previous contents; only that backing's
contents acquire the incoming view dependency. Range aliases lack absolute offsets,
so their updates conservatively retain possible old contents. Eager operands finish
before the current header is read, preserving replacement and termination semantics.

**Borrowed sum matching is a projection, not a copy.** The same distinction matters when a library
must inspect an owned `Option`, `Result`, or user sum without taking it from its caller. A match over
a stable place whose exact root/path pair is directly shared- or exclusively-borrowed reads the tag
and active payload in place; a descendant field fact never promotes an owning parent. The new path
admits Copy scalars/views (including `resource_ref<R>`), `string`, `buffer`, `writer`, ordinary dynamic scalar/AoS-record arrays, and finite acyclic
structs and tagged values built recursively from those forms; an array element obeys the same
closed grammar. Fixed and specialized arrays, other collections, owned resources, other opaque handles, and
other unsupported Move shapes remain on the existing borrowed-place diagnostic. The arm binding is
a read-only projection with the original static payload type, source generation, and no independent cleanup bit. Copy fields and
borrowed text leaves remain cheap reads, while an owned text leaf can use the existing explicit
`.clone()` operation. Aggregate and nested-sum clone operations are outside this capability. A
borrowed arm binding is not a stable place for a nested borrowed `match`; that use is rejected
without an owning fallback. Returning or retaining the whole non-Copy/Move payload is still an ownership error, while existing
Copy/view matching keeps its current result behavior. Keeping this as a
compiler projection over the tagged value's active-payload access path preserves **Nothing hidden**, avoids
a shallow Move aggregate copy, and leaves owning-place match, `else`, and `?` semantics unchanged.
A package-specific wrapper or alternate error/result API would create a second ownership model, so
the language capability is the correct boundary.

Stable `buffer` and `writer` fields, including nested fields and checked borrowed
match projections, support their existing non-consuming receivers: buffer
`.bytes()`/`.len()` and writer `.write(...)`/`.flush()`. The original owner keeps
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


**A Copy view read through a borrowed array projection keeps the projection roots.** Widening the
payload grammar to `array<str>` and AoS arrays of Copy records is unsafe if ordinary `Index` or
field projection silently treats the projected binding as static. Direct, field, and projected
bases therefore feed the same source generation and contained input/arena roots into return and
`borrow mut` retention summaries for every admitted region-bearing Copy leaf, including direct or
nested `str` and `slice<T>`. The implementation follows the canonical Copy/borrow classifiers, not
a `str` special case. A terminating index produces no bounds action or result. This is the existing
inferred-region model applied to a new reachable path, not a reference type or array special case.

**An owned string array reads through its existing view type.** `string` already has exactly one
non-owning form, `str`, and both share the two-word text layout. Ordinary `texts[i]` therefore
returns `str`: the array remains sole owner, existing root/region analysis ties the view to that
generation, and `.clone()` is still the visible owned-copy operation. This closes the real
tokenizer consumer without inventing a general reference type or hidden aggregate binding.

**A borrowed Move record array element is a call place, not a value.** Decoded artifact graphs store Move
records in ordinary AoS dynamic arrays. Loading `rows[i]` by value would either copy one owner or
require partial element transfer and cleanup, neither of which a read-only verifier intends. The
general completion is narrower and explicit: `inspect(rows[i])` is accepted when the selected
direct, imported, or function-value target declares that parameter `borrow`, the base is a stable
local/field/projection place, and its root is reserved from once-only index evaluation through all
later arguments and the call action. A same-root move, Drop, replacement, transfer, or mutable
borrow during that interval rejects; unrelated mutation remains valid. After index fallthrough, MIR
emits the bounds-failure branch at the indexed argument position, carries only a guarded descriptor
through later argument evaluation, and revalidates the root before LLVM forms and passes the
existing address at the call. A terminating index forms no guard, descriptor, later argument,
pointer, or call; a terminating later argument forms no pointer or call. No header/element owner,
cleanup bit, or allocation is manufactured. Returned views and views retained through existing `borrow mut`
summaries retain the array generation and contained region roots. Keeping by-value and `borrow mut`
element forms rejected preserves visible ownership and avoids a second partial-element state model.

**Structured owned errors complete the existing tagged-value model.** A native library error
needs owned message/detail fields because the foreign buffer dies at the call boundary, while a
compound operation may return a Move output through the same `Result`. Replacing that with numeric
codes, empty-string sentinels, or an opaque boxed error would create a second weaker error model.
The proper completion is recursive tagged Move payloads: `Option`, `Result`, and user sums derive
the same Drop plan as structs, drop only the active payload, and move/null it through owning-place
`match`, `else`, and `?`; an admitted borrowed-place match reads the payload without clearing its
source. The success path allocates nothing for an unused Move error. This is a general
language completeness fix with the database as consumer, not database error magic.

**Minimal generics must compose through ordinary package signatures.** Rejecting `array<R>` or a
top-level `query<P,R>` application inside a generic function leaves a package unable to implement
its own typed API and invites compiler-known DB entry points. L7 therefore permits nested symbolic
applications of the existing generic/container types and adds one closed structural
`RegionPlain` bound. Full substitution still precedes ownership/escape/MIR; there are no runtime
dictionaries, user traits, reflection, or newly legal concrete element categories.

**`SoaPlain` is a narrow layout proof, not a second generic paradigm.** D13 needs an ordinary
package function to return `soa<R>` while its public template is still abstract. Reusing
`RegionPlain` would be unsoundly broad because nullable and byte-view Rows are valid region values
but not valid concrete SoA element shapes. A separate closed `SoaPlain` bound states exactly the
existing nonempty primitive/`str` struct rule and grants only symbolic SoA formation; the template
interface carries that symbol for separate compilation, then concrete substitution precedes emitted
HIR/MIR. The batch remains the one Move owner and `soa<R>` remains the same borrowed view rooted in
that resource generation. This adds neither an owned SoA value nor a DB-specific compiler API.

**PostgreSQL delivery mode is an execution cost choice, not a Query identity.** A static Query's
SQL, Params/Row contract, binder, decoder, batch plan, and semantic fingerprint do not change when
one execution selects `SingleRow` or `PortalBatch(n)`. The public `Delivery` addition and the
rows/statement ABI implementation still change their owning interface/implementation hashes once,
so affected per-unit dependency keys and object caches invalidate when those changes land; runtime
mode selection creates no further cache identity. The choice therefore stays in the explicit
driver-qualified execution-option slice. Both direct and prepared execution enter one libpq result
state machine, retain Params until protocol completion, and expose partial-server-failure timing
instead of pretending bounded delivery is atomic. A direct `one_native` multiplicity remains
pending until clean protocol completion: normal drain preserves the SQL effects of DML `RETURNING`,
while a late server failure or explicit timeout wins. Absence of Delivery never enters this live
state machine and retains the shipped caller-synchronous BufferedFull timing, including its existing
nonblocking deadline completion. Prepared parity is a separate
formation rail because its statement state must retain the producer parameter-name resolver.
Binary wire formats remain a separate rail because they change bind/decode representation rather
than result delivery lifetime.

**A caller-supplied arena is monotonic across a late error.** `one_native` must clone a validated
first Row before mutating the rows generation to probe multiplicity. That copy is visible through
the required `out` argument and happens exactly once. If Cardinality 2 or a later protocol,
deadline, COPY, or cleanup error wins, no Row is returned, but those exact first-Row clone bytes stay
allocated until the caller's arena scope ends. The package neither hides a scratch arena nor
pretends it can rewind caller storage; zero rows and an invalid first Row allocate nothing in `out`.

**A row error does not silently choose transaction effects.** A streamed validation, decode, or
batch-storage error is already the primary caller-visible failure, but libpq may still own an
effectful `RETURNING` protocol. Align destroys unpublished values and drains without further decode
under the original absolute deadline, preserving normal completion effects when time remains. Only
deadline expiry cancels; the first row/storage error remains primary, while the connection or
transaction state exposes whether completion or cancellation won. Rows therefore retain both the
absolute deadline and the original duration needed by recovery.

**A deferred or unknown native subprotocol fails closed at every result consumer.** A COPY result is
not an ordinary invalid rows result: libpq cannot reach the terminal result until the COPY exchange
itself is consumed or terminated. Shipped synchronous and timeout executors can already observe it;
the rule is therefore a pre-stream PostgreSQL result-status closure, not only a streamed-rows arm.
Pipeline sync/aborted results likewise leave connection-global pipeline mode until an explicit
pipeline-exit operation, which this rail does not own. Every package-owned PGresult consumer clears
COPY, pipeline, or an unknown numeric status once, immediately poisons/closes, preserves an earlier
owned error or silent Drop, and then releases package owners. No later result drain, COPY operation,
pipeline exit, cancel, transaction probe, or blocking restoration runs on that connection.
Supporting libpq 17 or newer does not mean assuming a future status is drainable.
The separate Rust prepare and migration executors are part of the same consumer audit. One private
Rust classifier exhaustively identifies the complete libpq 17 numeric status set before a tool
reads result rows or issues follow-up SQL; this pure classification loads no new symbol and does not
raise the current client floor. A null result, COPY status, partial single/chunk row result, pipeline status,
or unknown numeric status copies the available diagnostic, clears the current result when present,
immediately finishes and nulls the connection owner, and permits no rollback, deallocation, row
access, or later libpq call. Known complete results retain their existing tool error mapping.
Because migration sends complete user SQL through synchronous `PQexec` but owns no COPY exchange,
canonical PostgreSQL migration screening also rejects a top-level first-token `COPY` before URL
access, target open, or native work. The screen classifies each complete statement once in source
order, so `COPY; BEGIN` reports COPY while `BEGIN; COPY` reports transaction control; only after
that pass can Forbidden-count validation win. Preparation uses `PQprepare`/`PQdescribePrepared` and
does not execute COPY; other tool SQL is fixed, but neither fact substitutes for fail-closed status
handling.

**Stream protocol state precedes status-to-error mapping.** The zero-row `PGRES_TUPLES_OK` terminal
changes the expected next event to null. Any later non-null result is therefore the streamed-sequence
error even when its ordinary standalone status would map to a native execution error. Its status
still chooses cleanup: ordinary known statuses clear and drain, while COPY, pipeline, and unknown
statuses clear and close immediately. This separates deterministic error precedence from the
safety action required by the native subprotocol.

**Context-backed static validation stays in the settled execution phase.** The generated
static-option validator needs an execution context, while overlap is deliberately checked only
after static validity. Direct PostgreSQL delivery therefore preserves the shipped order: validate
descriptor/options/restriction and live state, allocate the context, run generated static
validation, acquire the lease, then bind and call libpq. Moving static validation before live state
or moving the lease before it would change observable error precedence and allocation behavior.

**A deadline is checked at the last reversible pre-send point.** Enabling libpq nonblocking mode may
consume the remaining operation budget. Direct and prepared explicit delivery therefore re-read the
monotonic clock immediately afterward and before send. Expiry restores blocking mode and returns
Timeout with zero send, selector, and cancel calls; failed restoration poisons/closes. This preserves
the shipped D9 rule that effectful SQL never starts after its deadline has already expired.

**A live native protocol requires a complete consumer lease inventory.** PostgreSQL catalog and
EXPLAIN originally used synchronous full-result libpq calls, so D12 checked their live connection
but did not give them the typed-execution lease. That was harmless only while every PostgreSQL rows
constructor also completed its libpq protocol synchronously. Single-row/chunked delivery keeps the
connection protocol-busy after return, exposing the omission. The lease fix is one smaller prerequisite,
not a delivery special case: every catalog and common/native EXPLAIN call acquires the same lease,
holds it through result/context cleanup, and rejects overlap before libpq. Both subsequent direct
and prepared streamed-delivery PRs depend on that general closure. The separate shipped-result
status prerequisite follows it because that safety repair is independently useful without a public
surface, ABI, or libpq-version change.

**A named `region` is a destination capability, not an allocator abstraction.** Compound
database reads and streaming decoders need ordinary library functions to construct caller-owned
arrays and strings without falling back to hidden heap allocation. `arena out {}` exposes only
the existing arena's allocation destination as a scope-limited capability. Passing `out:
region` neither transfers the arena nor makes allocation implicit: the destination remains
visible at the call site and the result remains bounded by the same inferred region lattice.
There is no allocator trait, lifetime parameter, cross-arena sharing, or automatic copy. An
explicit `clone_in(out)` marks the unavoidable transition from a short-lived input view to
owned output.

**Pure does not make a destination region Send.** Allocation into a named arena can be Pure for
ordinary sequential evaluation while still requiring exclusive lexical ownership of that arena's
cursor. The `region` capability therefore cannot cross any parallel-worker boundary: `spawn` and
`par_map` share one worker-transfer provenance check, independent of effect inference. It follows
concrete callable targets and their capture environments recursively, including nested function
values, moves, joins, and helper summaries; unavailable provenance is non-Send. A noncapturing
function has no environment and remains admissible. Sequential direct calls, closures, `map`, and
`reduce` remain valid when the normal region analysis proves the lifetime.
This keeps parallel safety in the general capability rule instead of making an allocating package
Impure or adding a package-specific synchronization exception.

**Static SQL is one statement-artifact mechanism, not a Query-only exception.** A row-returning
Query and a rowless command differ only in Row/result/decode data. Both use the same item identity,
source/wire SQL split, generated Params binder, retention plan, per-driver checked state, producer
implementation hash, and exported typed contract. This keeps the minimal SQLite insert vertical
from inventing a second compiler path. A portable CheckedRequired descriptor means checked on every
permitted driver; mixed SQLite/PostgreSQL evidence remains visible instead of collapsing to a
misleading boolean.
The artifact fingerprints the complete reachable structural Params/Row definitions, not only their
names. A Query additionally owns a static metadata plan and generated materialization thunk, so
runtime inspection remains possible across separate compilation without reflection or reading
source/metadata files. Checked metadata and migration/schema identities have versioned exact codecs
and independent goldens; “canonical” is never an agreement between two copies of the same encoder.

**A bounded encoder is a destination policy, not a second format.** A consumer that must reject an
oversized persisted artifact cannot safely call an unbounded encoder and discard the result. The
bounded operation therefore shares the exact typed encode plan and every scalar/escape/descriptor
writer with the ordinary operation, while its destination enforces an inclusive byte ceiling
before growth. Success bytes match by construction, the owned result makes allocation visible, and
limit failure is an ordinary `Result`; no estimator pass, dynamic JSON tree, alternate canonical
rules, or partial prefix becomes a second way.

**Database configuration is closed, scoped data.** Connection, static statement, prepare, execute,
transaction, metadata, and EXPLAIN options have distinct finite sums and separate common/native
slices. Their first-release variants, defaults, and conflicts are part of the API contract, not
driver-selected examples. A requested variant is applied or rejected before SQL send; it is never
stored in a reflection bag or ignored for portability. Each milestone lands the option type its
operation consumes, while the later cancellation milestone completes shared machinery rather than
replacing a provisional API.
Connection-global native state also has an explicit owner: SQLite v1 permits one active execution
lease per physical connection. A second Copy execution view cannot overlap timeout/statement state;
it fails before mutation or native access, and the owning stream alone restores state on
exhaustion, error, or Drop.

**Catalog output owns its destination, and exceptional migrations fail dirty.** Metadata and plans
copy flat records and strings into a caller-named region before native buffers die; multi-term
keys/indexes are repeated rows rather than nested hidden allocations. Migration SQL is atomic by
default. Every live migration command names its entry graph, catalog, driver, and matching target;
ambient configuration cannot redirect it. A visibly transaction-forbidden one-statement file
records Applying before native execution and blocks on ambiguous failure until checksum-bound
operator repair. Query nullability is similarly fail-closed: engine-reported query evidence is
retained, ambiguous evidence remains `Unknown`, and catalog `NOT NULL` alone cannot remove runtime
NULL checks after joins or expressions. Metadata detail is a finite projection matrix, not a
best-effort property bag; identifiers are validated before native access. These choices expose the
costs that cannot be wished away: result retention, live-schema identity, and non-transactional
side effects.

**An aggregate constant is a `slice<T>`, not an `array<T>` — ownership is a property of the type.**
A top-level array constant (`PRIMES := [2, 3, 5]`) could have been an owned `array<T>`, but that would
contradict the model: ownership is decided by the *type*, and a compile-time table owns nothing. It is
the exact analogue of a `str` literal — `GREETING := "hello"` is a `str` view of static bytes, not an
owned `string`; so `PRIMES` is a `slice<i64>` view of a static table, not an owned array. This falls
out of the region lattice for free: the elements are one **per-unit read-only data** table and the
constant is a `Static` `{ptr,len}` view of it, so it is shared (never copied), returnable from any
function, and never dropped — with no new mechanism. It also keeps **one way**: indexing, `.len()`,
slicing, and pipelines reach it through the existing borrowed-`slice<T>` paths, so there is no
array-constant-as-value seam and no allocation. Per-unit (not whole-program) rodata is the settled
storage: each importing unit rematerializes the constant from its exported initializer source, which
is exactly what makes cross-unit edits invalidate dependents through the interface hash for free. An
`array<T>` annotation is therefore rejected, not accepted-and-coerced — the type would be a lie about
ownership.

**Imported public constants fold through the same definition-time evaluator.** A qualified
`module.NAME` in an initializer uses the declared import and `pub` visibility, then resolves the
same fixed type and value as a local reference. This keeps the exported source re-checkable in
each importing unit and lets transitive interface hashes invalidate consumers when an underlying
value changes. Private references fail before publication. Aggregate aliases remain excluded
because each table is rematerialized as private per-unit read-only storage.

**A heap record builder reuses nominal type identity and compile-time Drop, not a runtime record
descriptor.** Once a consumer needed runtime-sized record arrays, three possible designs existed:
serialize records through JSON, add a self-describing structural record-builder wire, or extend the
existing typed builder. JSON would turn an in-memory ownership operation into an encoding round
trip. A second structural wire would disagree with Align's nominal record identity and duplicate
interface versioning, layout, cache invalidation, and Drop facts. The typed extension is the one-way
answer: the compiler already knows the exact record definition and recursively generated Drop plan,
so the runtime header still needs only storage state. The safe heap predicate is deliberately
narrow—Copy scalars, free-standing `string`, and nested records of the same class. Views belong to
the explicit-region builder; other owned collections wait for their own recursive cleanup proof.
That split keeps allocation visible and lets realloc move raw record bytes without inventing hidden
arenas, reflection, or callbacks.

Plan231 qualifies inline fixed arrays of primitive Copy scalars under that same rationale:
no reachable view, child owner, hidden allocation or relocation-sensitive address exists. The
existing whole-field Copy read makes a stored dimension array observable without adding
a new borrowed-payload class. Exact zero-size layout requires logical element counts without payload allocation
or byte reads; it must not be coerced to a one-byte stride. Fixed Move/view/record elements remain
outside this capability because they require their own complete element/projection proof.

---

## The lambda philosophy

Lambdas (`fn x { ... }`) pass behavior to pipelines and other functions without
requiring a top-level declaration for each callback.

An inline pipeline lambda is lifted to a function with extra parameters for its Copy
captures. The compiler snapshots each stage's captures at its written position, then
evaluates terminal arguments and snapshots terminal captures. The fused loop reuses those
values. A captured view retains its owner dependency across intervening arguments, so an
ownership-changing `init` cannot leave the callback with a dangling view. No separate
closure environment is needed on this path.

A stored or passed capturing function value instead uses a frame-local environment.
It may be called while that frame and its borrowed captures remain live. Binding a lambda
therefore does not imply heap allocation or permission to return it. Returning function
values and carrying a capturing environment beyond its frame remain deferred; wrapping
the binding in an `arena` does not extend that environment's lifetime.

A spawned literal needs a fresh environment for each task. A frame-local slot reused by
a loop iteration would let concurrent tasks observe overwritten captures. The visible
`task_group` scope owns these environments and result slots until every task has joined.
Other values allocated in its body retain their ordinary ownership, and arena-only
operations still need an explicit `arena`. The same lambda syntax thus supports direct
pipeline calls, frame-local function values and structured tasks with distinct storage
lifetimes. Plan259 adds owned inputs only to the task's single invocation, as described below.

The **Side Effect Rule** completes the picture: a `par_map` lambda must be Pure (it may read
captured values but not mutate external state), and every worker capture must independently be
Send. In particular, the Copy `region` capability is non-Send because it can advance one shared
arena cursor, and a function value that closes over that capability remains non-Send at every
nested capture depth. A `task_group` task, by contrast, *may* be impure — it performs I/O — and its
safety combines transitively Send capture snapshots with shared-backing protection. Copying a
view descriptor does not copy its bytes: task-side writes are forbidden and the group retains
caller-side protection until join, independently of handle liveness. Producer-checked access
summaries preserve that rule through helpers and callbacks. Publishing at spawn overlaps caller
work; caller-assisted joining retains progress when the worker pool is saturated. Plan180 owns
the exact access record and publication/reclamation invariants.
Successful-Wait evidence follows the Result value only through transparent local/control
operations. It is not inferred through a call, return, capture, import, or aggregate: those
boundaries would require a second hidden effect/provenance summary. Each fallible Wait also has a
generation-local identity. All earlier Waits for one drained task generation must resolve Ok before
that generation is complete; a later empty Wait cannot erase an unresolved or failed result.
Failure invalidates the covered generation. Every Spawn advances the current task generation and
stales prior Wait proofs. With an unresolved Wait it also invalidates old Tasks; otherwise a later
successful Wait can cover old and new tasks.
Once completion exists, a later no-task Wait cannot make an initialized result slot unsafe, so its
unhandled Result does not revoke the earlier fact. Loops use stable syntax-site proof tokens and a
header fixed point before joining breaks; this both converges and prevents traversal order from
erasing an earlier iteration's unresolved or failed Wait.
This lets stored Result handling remain ordinary source code while keeping `get()` safety visible
and mechanically local.
The Task handle carries a separate compiler-only origin for the group and generation that created it. Because the
handle is Move, transparent local/control moves preserve that origin; opaque boundaries do not.
Nested groups push a new identity without hiding outer facts. Therefore an inner Wait cannot
authorize an outer Task, but an outer Wait Result handled inside the inner group updates the outer
fact. `get()` consults that origin rather than the current nesting position. Independent Copy
results are copied out without consuming the handle; self-contained Move results consume it and
transfer their storage once. Group exit filters proofs by group identity: an inner Wait Result
carried out as the block value loses its inner proof and cannot authorize an outer Task, while
proofs naming still-active outer groups remain. Plan228 supplies the owned-result lifecycle below.
Ordinary sequential pipeline callables may also be Impure: deterministic input/stage order and
`where` guards preserve their observable behavior. Their inferred effect is optimization evidence,
not a rejection rule. Purity is inferred, never annotated, and is still weaker than
non-trapping/total execution.

---

Owned structured-task results ([Plan228](impl/228-task-owned-results.md)) let a worker
produce a contiguous output band with ordinary explicit allocation and sequential/SIMD work.
The caller collects named handles in logical order. The complete result graph contains no
borrowed authority, so it may outlive the group; this does not widen capture permissions.
Copy get remains repeatable. Move get transfers once, while the group retains conditional
cleanup for untaken results across waits. One canonical Drop plan handles both owners,
and every error path joins before cleanup. This completes the reserved result lifecycle
without introducing a second parallel model or hidden output copies.

Owned structured-task inputs ([Plan259](impl/259-task-owned-captures.md)) use the same
by-value ownership rule as ordinary calls. A literal task runs once, so it can consume a
self-contained owner; a repeatedly called function value cannot. MIR therefore publishes the
lifted target and capture operands directly, without a reusable owning Fn intermediate.
The transfer ends caller backing authority before a worker can run. Ordinary parameter Drop
and owned-result cleanup cover the two sides of the call. The existing positional file handle
has no borrowed variant or hidden cursor, so moving it preserves admitted source identity;
returning it permits bounded read-window reuse. This does not make arbitrary native owners,
GPU resources or process-global signal leases transferable, and it claims no startup speedup.

## The loop philosophy

Align has exactly one loop construct, and it is deliberately narrow: `loop { ... break value }`.
**The pipeline owns the data path; `loop` owns the control path.** Traversing a collection is
`map` / `where` / `reduce` — that is not a style preference but what lets the compiler see
*which* data-parallel operation the code is (SIMD, fusion, offload). So `for x in xs` does not
exist: it would compete with the pipeline for the same territory, split the culture, and hide the
map/filter/reduce structure the compiler needs. What the pipeline cannot express is iteration
whose trip count is decided by the iteration itself — read until EOF, retry with backoff, drive a
protocol, pump a state machine to convergence. That category needs exactly one tool, and `loop`
is it.

**Why not recursion?** "No loops, use tail recursion" was considered and rejected — not on taste,
but because guaranteed tail-call optimization structurally conflicts with four load-bearing
decisions:

1. **Drops and regions kill tail position.** Move types drop at scope end and arenas free at
   scope end, so any frame holding one cannot tail-call — the cleanup runs *after* the call. This
   is the same reason Rust rejected implicit TCO. I/O pump loops are exactly the frames that hold
   Move values (`reader`, `buffer`), so TCO fails precisely where loops are most needed.
2. **`?` kills tail position.** The one error model makes sequential loops fallible, and
   `r.read(buf)?` followed by anything is not a tail call. An error model and a recursion-based
   loop model fight each other.
3. **Nothing hidden.** Whether a call is in tail position is invisible in source; a one-line
   refactor silently turns O(1) stack into O(n) and surfaces as a runtime stack overflow. Align
   does not build hidden failure modes into its basic iteration idiom.
4. **Compiler- and AI-hostile.** A loop back-edge is the friendliest CFG LLVM can get;
   reconstructing loops from recursion is the fragile inverse. And accumulator-threaded tail
   recursion is a known bug source for both humans and models, while `loop` + `mut` state is not.
   Recursion-as-iteration loses on all four alignment axes at once.

Recursion remains useful for parsers and tree walks; it is for
recursive *problems*, never a substitute for iteration, and Align guarantees no TCO.

**Why not `while`?** `while cond` is a second loop form that cannot yield a value; `loop` with
`break value` subsumes it and stays an expression like `if` / `match` / `arena`. **Why no
`continue` or labels?** Minimality with an exit: skip-to-next is an `if` around the rest of the
body, and a nested loop needing a two-level exit is a function waiting to be extracted. Both can
be revisited on real-code evidence; starting without them is the smaller regret.

A warning that recommends a pipeline for an indexed collection walk is planned but not
implemented. The `loop` surface also makes allocation-in-loop, branch-in-hot-loop and
`prefer-pipeline-over-vecN` diagnostics possible; their detection rules remain deferred.

---

## Immediate materialization advice

A direct `.to_array().sum()` requests an intermediate collection when the
existing fused sum may be sufficient. A structural check-time warning makes
that choice visible without removing allocation, changing callable execution
or guessing hotness. Named/reused arrays remain ordinary intentional storage.
The advice says "consider": storage donation or optimization may already remove
an allocation, and a manual edit must retain intended types and stage boundaries.
[Plan98](impl/98-immediate-materialization-lint.md) owns the finite typed shape.

## The SIMD philosophy

`select(m, v, 0)` uses the vector to establish the lane type. Broadcasting the evaluated scalar
allows one masked expression to preserve exact integer and floating-point bits. The mask establishes
which lanes to select and can come from a comparison of a different numeric family of the same width.

Align does not try to make developers write SIMD.

Align makes ordinary code naturally SIMD-friendly.

Examples:

```text
map
reduce
scan
where
mask
```

These should lower naturally to vectorized code. The point is *structural*: contiguous arrays mean a
pipeline walks memory sequentially (no random jumps), and safe primitive conditional reductions can
lower to a mask + `select` — so the predictable shape, not hand-tuning, is what keeps hot loops
vectorizable. A callable after `where` **is control-flow guarded** unless it is separately proven safe
on an inactive lane; safe field operations and builtin reducers retain the mask/identity-select
shape. Pure alone is insufficient because a Pure function may trap (audit: `impl/12` §3.1).

**Branchless is for vectorization, not because branches are slow (recorded 2026-07-04, external
design-note review adoption).** Modern branch predictors (TAGE-class) make well-predicted branches
near-free, and scalar CMOV chains create data dependencies that can be *slower* than branching.
Align's masked `where` form exists because select/predication enables SIMD for operations that are safe
on inactive lanes, not as a scalar-branch-avoidance dogma — don't cargo-cult branchless into scalar
std code or speculate trapping callables. The one
exception where branchless is mandatory is `std.crypto`'s constant-time requirement (see
`open-questions.md`).

SIMD lives in two layers, and the split is deliberate. **`vecN<T>` / `maskN<T>` are an escape hatch**
for hand-tuned fixed-width register kernels (a dot product, an FMA loop, a FIR filter) — they are
*always* a fixed size, so they can be a `Copy` register value with a constant `sizeof` and constant
lane indices. **The pipeline (`map` / `where` / `reduce`) is the main road**, and it never names a
width — which is exactly why a future scalable ISA (SVE/RVV) lives here invisibly: the same source
lowers to a fixed-width loop on NEON/AVX or scalable predicated codegen on SVE/RVV, chosen in the
backend. That a width is *not* in the source is consistent with "nothing hidden": a vector length,
like the AVX-vs-NEON choice itself, is a hardware detail, not a semantic effect — so hiding it (unlike
allocation, errors, or parallelism, which are real effects) is correct, not a leak.

Integer vector bit operations use the scalar lane contract, including masked shift
counts and signed right shift. `round_even()` names the rounding policy required
by image resampling while preserving `round()` for ties-away consumers such as
PCM encoding. Both are complete scalar/vector families, Pure and allocation-free.
Numeric operand context supplies scalar/vector candidates without changing the
exact result type or replaying source checking; typed operands and control joins
still determine one exact type. [Plan 225](impl/225-integer-vector-round-even.md)
owns the implementation and validation boundary.

For the layout itself, Align takes the **explicit `soa<T>` over automatic inference** road. The safe
core has no raw pointers or field-address-taking, so a struct array's physical layout is
semantically unobservable — the compiler *could* silently turn `array<User>` into struct-of-arrays.
We deliberately don't: a silent layout switch hides performance (against "predictably fast") and
needs an opaque heuristic. Instead the choice is one visible token — `array<User>` (rows) vs
`soa<User>` (columns) — and the compiler does the field-wise column lowering *under* that type. So
the decision is explicit and predictable; the mechanism is automatic. It is the principled,
first-class form of the "split it into parallel arrays by hand" trick every data-oriented programmer
already reaches for.

### Where the SIMD actually comes from (and why the default build is conservative)

Align targets the real deployment world — **cloud and containers, where you build once and run on an
unknown, varied fleet** (Intel/AMD/Graviton, feature-masked or live-migrated hosts). A binary baked
for the build host's CPU (`native`), or for a high fixed baseline like AVX2, would crash (`SIGILL`)
on some hosts. So the philosophy splits SIMD by layer:

- **Generated code** is fixed at build time, so it targets a **safe, portable per-arch baseline by
  default** (`x86-64-v2` / `armv8-a`). `native` and higher baselines are **opt-in** — one good
  default, visible opt-in, never hidden. The right frame is a *portable per-arch vectorization
  strategy*, not one fixed width: on fixed-width ISAs (AVX/NEON) the baseline is 128-bit + a scalar
  remainder, but on a scalable ISA (SVE/RVV) it is scalable *predicated* codegen — one binary that
  adapts its vector length at run time, not a 128-bit cap. MIR stays width-agnostic precisely so the
  backend can make that per-arch choice (`impl/04 §4`, `impl/05 §5`).
- **Wide SIMD on a varied fleet comes from the library**, via *runtime* CPU-feature dispatch (the
  binary detects AVX2/NEON at run time and falls back safely). This is why the library leans on
  portable dispatching crates rather than hand-written intrinsics: it adapts per-host *and* stays
  multi-arch (x86-64 + aarch64) from one source. The heavy SIMD work (JSON, string scan, bulk copy)
  lives here precisely because this is the only layer that can adapt at run time.

The lesson: for an AOT language aimed at the cloud, "automatic SIMD" is not a single fixed target —
it is a conservative portable floor in the codegen plus runtime-adaptive SIMD in the library.

---

Explicit CPU selectors reject missing, empty, unknown, embedded-NUL and
wrong-architecture names before artifact work. LLVM validates names for the
selected architecture. `emit-llvm` and `explain-opt` use the selected profile's
pipeline, code-generation level and size attributes; raw IR precedes optimization
but includes those attributes. `explain-opt` reports per-unit observations with
runtime LTO off; it does not describe a linked ThinLTO executable.

## The GPU philosophy

Align is not a GPU language.

Align only seeks to keep future GPU execution possible.

It prefers data-oriented operations because they map naturally to the following.

```text
CPU
SIMD
GPU
```

---

## The string philosophy

String processing uses byte views and explicit output storage. The goals are:

```text
scan once
zero copy
builder based output
string pools
```

Repeated scanning should be avoided. A delimiter-set search returns a byte
offset so the caller can slice the original UTF-8 text at that position.
Matching complete scalars prevents a shared encoding byte from selecting the
middle of a character.

**Owned `string` stays `{ ptr, len }` — no Small-String Optimization.** SSO (inline
`{ ptr, len, cap }` with a tag bit) was considered and rejected: it adds a branch to every
access and breaks FFI pointer stability, while Align's arena model already avoids the
small-`malloc` churn SSO targets — so it trades "predictable performance" + "nothing hidden"
for a marginal win. (Settled in `open-questions.md`.)

**Output writes into a `builder` sink, not a returned string.** The library convention is
`write_json(borrow mut out: builder, …)` over `to_json() -> string`: serialization/formatting append
into a caller-provided buffer (often arena-backed), so complex output costs zero heap
allocations. Paired with read-oriented `std` APIs returning views (`str`/`slice`/`bytes`)
rather than owned copies, this makes zero-allocation pipelines the default. (A std design
rule — `open-questions.md` Future "Library architecture principle".)

Naming the existing text builder lets a direct helper share one accumulation
walk. The type remains one opaque Move owner: exclusive borrowing permits append,
shared borrowing permits observation, and only an owned receiver may finish.
Ordinary exclusive replacement keeps its existing Drop-before-store semantics.
No aggregate or callable admission, runtime representation, or hidden allocation
is needed for this factoring boundary. [Plan 82](impl/82-text-builder-parameter-plan.md)
records the source and imported-call closure.

---

## The JSON philosophy

**Document serialization (R158).** A validated document already owns a structural
tape and exact source-token spans. Encoding that tape through the existing
bounded builder preserves arbitrary tool-schema keys and numbers without a
second dynamic value tree, lossy float conversion or application scanner.
Retaining validated string escapes avoids unbounded decoding scratch under a
tiny output cap. The independent owned result makes source expiry explicit;
typed schemas and their numeric spelling remain separate existing contracts.
[Plan237](impl/237-json-doc-encoding.md) defines that composition.
[Plan238](impl/238-json-document-render-options.md) adds an explicit ordinary
Copy policy record for document spacing and incremental string re-escaping.
These are presentation choices; exact numeric tokens, default bytes and the
owned bounded output contract remain. Boolean spacing avoids invalid arbitrary
separator text, and streaming scalar decoding avoids a hidden normalization
allocation. No model-template mode or lossy numerical emulation is introduced.

**R63 rationale (2026-09-10).** Standard JSON
numbers must not become invalid wire tokens merely because a record owns text.
The [exact contract](impl/47-json-numeric-contract.md) admits f32/f64 structurally,
rounds decode directly to the target width, and makes both encoders return owned
`Result<string, Error>`. Invalid nonfinite values are the caller's policy decision;
the codec reports `Error.Invalid`. Moving the grow buffer into the result exposes
ownership without another full copy and makes failure cleanup one normal Result
path. The finite spelling and integer fast path remain; performance is measured
before merge. This supersedes historical float exclusions and infallible encoder
results below; Plan193 subsequently admits mixed text in the owning graph. The separate
Copy-only scanner remains unchanged.


JSON is the de facto assembly language of modern APIs.

Align treats JSON as a first-class concern.

The goal:

```text
SIMD scanning
typed decode
zero-copy strings
field tables
arena allocation
```

"Typed decode" is written `u: User := json.decode(d)?`, not `json.decode<User>(d)`.
A decode's target type is return-position-only — it cannot come from the arguments —
so it is recovered from the expected type propagated from context (the binding
annotation, flowing back through `?`). Align deliberately has **no
expression-position type-argument syntax** (no turbofish): the binding annotation is
the single place a type is written ("one way"), and refusing `f<T>(x)` removes the
`<`-vs-comparison parse ambiguity at expression position outright — the same
ambiguity that pushed Go to `f[T](x)` and Rust to `::<>`. When context supplies no
type, that is a hard error asking for an annotation, never a silently-defaulted type.
(Settled 2026-06-22; see `open-questions.md`.)

Decode is **strict and exactly-once**: every declared field must appear once; a missing *or duplicated*
declared field is an `Err`, never a serde-style silent last-wins (undeclared keys are the only thing
skipped). The reason is the one error model: decoding into a fixed struct, a duplicate key is a data
error, and surfacing it as a value beats a silent partial decode — "nothing hidden". This is the
contract of both the fallback and speculative paths. The speculative duplicate-key gap was closed
on 2026-07-02; `open-questions.md` retains the fix and regression record. (Settled 2026-06-29.)

**Completeness has three tiers, not one type (settled 2026-07-18).** "Complete JSON" is typed
decode/encode over the full type matrix (schema known), a lazy `json.doc` view (schema unknown),
and a `json.scan` streaming source (larger than memory). Each serves a different input model
("one way" per job). Three restrictions define the shape:

- **No serde-style value tree.** A recursive `JsonValue` heap tree is per-node allocation and
  pointer-chasing — the exact cost model Align exists to avoid ("nothing hidden", data-oriented) —
  and would drag recursive enums and a map type into the language. The simdjson-style on-demand
  view gets the same capability from the machinery Align already has: the SIMD structural index,
  arenas, and region-tied borrowed views. Objects-as-data (dynamic keys) are covered by ordered
  member iteration on the view, so **no map type enters the language** for JSON's sake.
- **Unions discriminate by shape, restricted until deterministic.** A JSON `oneOf` maps to a sum
  type whose variant payloads occupy pairwise-distinct shape classes (Str/Number/Bool/Object/
  Array), checked at compile time — so decode is a single-byte O(1) dispatch, no backtracking, no
  ordering sensitivity ("compiler-friendly by restriction"). `null` is not a class; absence is
  `Option`'s job everywhere (one absence representation).
- **Streaming rows are Copy-only.** `json.scan` reuses one row slot without a per-row arena or
  `Drop`, so semantic checking admits only rows whose complete reachable definition graph is
  recursively Copy under the canonical `DropPlan`. This is a scanner-only restriction; ordinary
  JSON decode and the declaration's other uses retain their own explicit ownership contracts.
- **Decoded text follows its declared ownership.** A transitive `string` selects one recursive
  materializer; each string and array spine is individually owned, while `str` retains the existing
  input/explicit-arena rule. Mixed graphs need no clones to compose those types. Fully owned results
  outlive input and arena; mixed results retain both conservatively. Encoding shared-borrows either
  graph and produces independent output. Plan193 extends the same acyclic depth-128 graph and V4
  descriptor rather than introducing another API, allocator choice or ownership model.
- **A target-local JSON descriptor is never ambiently authenticated.** Per-unit serialization wraps
  it in the canonical target triple, object format, and complete relevant ABI tuple and validates
  that envelope before reading an offset. The frontend target cache key remains redundant
  partitioning, not evidence. Public non-generic records participate in interface identity;
  private records and concrete consumer monomorphs participate only in implementation identity.
- **Integer display follows declared signedness through the runtime call.** A template `IntHole`
  retains its exact `Ty::Int`; codegen chooses the signed or unsigned decimal builder ABI after
  sign- or zero-extension. This keeps full-range `u64` JSON canonical without a JSON-only formatter
  or signed reinterpretation.
- **Request 6's scanner generic boundary is concrete-row-only.** Concrete generic monomorphs such
  as `Wrap<i64>` remain eligible after row resolution, and ordinary generic calls use expected-return
  propagation owned by `align_sema::Checker::check_generic_call`; numeric `IntVar`/`FloatVar` retain
  deterministic `i64`/`f64` defaults. An unresolved `Wrap<T>` / `json.scanner<Wrap<T>>` type argument
  inside a generic function keeps the exact resolver diagnostic `instantiating a generic struct
  with a type parameter ('Row<…>' inside a generic function) is not supported yet`; that capability
  is a separate compiler prerequisite, not an implicit extension of the scanner surface.
- **The catalog carries no dangling entries.** `validate<T>` (decode-and-discard is validation),
  `token` (no consumer; doc + scan cover it), and `field_table<T>` (compiler-internal) were
  deleted rather than left "spec'd but unimplemented" — a catalog entry is a promise, and unkept
  promises are exactly the "this works, that doesn't" fragmentation the completeness push removes.

---

## The entry-point philosophy

The source entry has one C-compatible boundary, not an arbitrary Align function exported under
the special name `main`. No-argument `main` is Unit, exact i32, or
`Result<(), Error>`; the argv form is the Result form. Exact i32 already is the C ABI. Unit and
Result go through one generated i32 wrapper, so exit behavior is defined without teaching the
language about additional platform entry ABIs. Rejecting every other return type is preferable to
silently exposing a bool, float, or aggregate under C's `main` symbol.

Native argument bytes enter the text model only after complete UTF-8 validation, including the
program name. Invalid text uses the existing Invalid exit/reporting path before body execution
or argument-array allocation. This keeps every published `str` valid without lossy decoding
or a second argument API. Accepted text remains borrowed from process-lifetime argv storage;
only the header array is allocated and owned. No-argument entries need no argument admission.

## The safety stance

Align is intentionally positioned between the following.

`unsafe` authorizes an invocation site, not a value that can carry invisible permission elsewhere.
An extern may therefore be called directly or used by an immediate non-escaping callback consumer
inside `unsafe`, but it cannot become a first-class function value until the language has an
explicit unsafe-callable type. This keeps foreign execution lexically visible.

**Generated native callbacks are producer-selected, not a second FFI surface.** Some native
libraries call application behavior synchronously, but exposing raw callback pointers or a general
export annotation would let ABI, lifetime, effect, and unwind obligations drift into application
convention. A trusted compile-time package producer may instead select one exact noncapturing
target and cause the compiler to emit a nominal descriptor and package-specific C trampoline. The
package contract owns the complete ABI and malformed-input policy; source can neither construct nor
reinterpret the descriptor. This reuses ordinary effect/provenance/cleanup facts while keeping
closure allocation, unsafe permission, native pointers, and callback-frame views out of the public
language. Invocation-scoped callback views are non-Send: direct, imported, and concrete indirect
helper facts preserve that provenance to every `spawn`/`par_map` sink, while an unresolved target
fails closed. Persisted native semantics remain a separate package concern: for example, SQLite
collations still need versioned ordering identity and migration/`REINDEX`, even if their callback
body is statically proved Pure.

Raw memory stores flat values, including `raw` pointers themselves. This is the honest representation
for a package-owned native handle slot: the address remains an address, its load/store stays visibly
`unsafe`, and no database or other FFI wrapper needs an integer cast or a compiler/runtime-owned
handle registry. Safe public resource types still hide that representation and own exactly-once
cleanup.

Native ABIs also need an actual null pointer. `raw.null()` forms it explicitly inside `unsafe`; it
does not introduce a second optional-value model into ordinary code. `Option<T>` remains the only
language-level absence, while raw ABI sentinels remain visible and grep-able at the boundary.
An immutable module constant may use the exact initializer `NULL: raw := raw.null()` so a package
can name that universal sentinel once. The compiler folds it directly to the existing null leaf:
there is no runtime constructor, hidden allocation, general call evaluation, or route to a non-null
pointer, and normal expression-level construction stays visibly `unsafe`.

A declared non-Unit return is also a control-flow obligation. The compiler accepts a path only when
it produces the declared value or provably does not continue; it never repairs reachable
fallthrough with an ABI-dependent implicit value.

Safe code relies on compiler-checked ownership and regions. Raw memory access and native calls
require an explicit `unsafe` block, keeping the obligations outside those checks visible.

---

## The performance philosophy

Stated by the owner (2026-07-11, the optimization consultation): the ideal is that

> normally-written Align compiles to what an expert would have hand-tuned in Rust.

Three consequences shape every performance decision:

- **Preserve operation structure.** `map`, `where` and `sum` identify traversal, selection and
  reduction before optimization. This gives the compiler direct opportunities for fusion,
  vectorization and bounds-check elimination.
- **Measure data movement.** Read order, record width and unused fields affect memory traffic.
  The recorded SoA column-scan benchmarks attribute their gains to cache use; they do not
  establish a general speed advantage for the language.
- **Compare three implementations.** Benchmarks compare ordinary Align, ordinary Rust and tuned
  Rust. The design target is for ordinary Align to approach the tuned implementation while
  requiring less source-level optimization. Keep the programs and measurements reproducible.

`explain-opt` reports vectorization decisions, IR tests check lowering shapes, and allocation
owners check explicit resource promises. These checks detect specific regressions; benchmark
results still depend on the target and workload.

---

## The AI philosophy

Code should be straightforward to generate, read and revise. This constrains the language
against:

```text
complex lifetime systems
macro systems
multiple paradigms
excessive abstraction
```

The priorities are:

```text
predictability
clarity
consistency
```

---

## The resource-oriented north star

A sharpening of the AI philosophy, not a new direction (recorded 2026-06-28 from the `work/`
research sweep; benchmarks in `open-questions.md`).

The design aims to make resource costs visible in ordinary code, including code generated by AI.
The questions are whether the common forms use memory and computation predictably, whether
users can adapt them to limited hardware, and whether the toolchain can explain slow paths.

Align emphasizes SoA column access, fused pipelines, arenas, borrowed views, buffered I/O, and
dictionary IDs where those forms fit the workload. These choices can avoid intermediate arrays,
per-object allocation, copies, repeated flushes, and repeated string hashing. Their benefit
still depends on the program and input. The recorded benchmark examples include SoA column
scan ~11×, mmap view ~12×, buffered stdout ~355×, and dictionary-ID reuse ~21×; these are results
for their measured workloads, not general speed guarantees. Flat scalar-loop benchmarks reach
parity with Rust, which uses the same LLVM backend.

Consequences already in the design:

```text
- data layout and pipeline operations support soa<T>, fusion, and columnar group_by
- cost is visible (no hidden alloc / copy / async / thread)
- memory layout is a first-class, explicit choice (type- and scope-driven, never whole-program inferred)
- I/O is sink-first, buffered, region-scoped (mmap views, writev, io.copy)
- native operations that fill a `buffer` take only a bare `mut` local: the mutation and stable
  address are visible, while temporaries and immutable aliases fail before any syscall or entropy
  operation is formed
- std APIs make resource use explicit
- diagnostics explain resource mistakes in plain terms (the perf-rail lints)
```

The aim is to make efficient resource use easier to express on constrained hardware. Local LLM
inference is one long-term use case (recorded as a Future direction in `open-questions.md`).
It is not a v1 commitment and does not change Align into a GPU-only ML framework.

---

## Why `core.hash` is one dependency-free mixer over bytes

`core.hash` exposes a single canonical non-crypto hash (`wyhash`) over a byte view, not a generic
`Hash` trait over arbitrary values. Three forces converge on that shape:

- **One way.** A public `hash64` forces a decision the `group_by` perf work kept deferring — *which*
  hash is Align's non-crypto hash (FxHash vs `ahash` vs hand-rolled AES). Picking one canonical mixer
  and pointing every internal path (group_by, dict-encode, the JSON PHF) at it is the convergent
  answer; two "non-crypto hashes" would be the thing to avoid. Realized 2026-07-03: all three now
  route through the one `align_hash::wyhash` (see `open-questions.md`), replacing FxHash / FNV-1a.
- **Minimal-runtime identity over peak speed.** `ahash` (AES-NI) benched faster but adds a dependency
  and a cross-arch fallback to a runtime whose whole identity is small/zero-dep/predictable. `wyhash`
  is ~40 lines and dependency-free, with good avalanche behavior. The choice favors a smaller
  dependency surface over the measured speed gain; this tradeoff can be revisited separately.
- **No trait complexity.** Hashing arbitrary values needs a `Hash` derivation mechanism — a trait
  system Align deliberately doesn't have. Hashing a *byte view* (`str`/`slice<u8>`) needs none: the
  data-oriented core already hands you bytes. `hash128` returns a tuple, not a `u128`, for the same
  reason group_by returns columns — the small, explicit, data-shaped value, no new scalar width.

---

## Why unfinished builders expose scalar lengths

A progress counter needs only the producer-owned initialized count. Returning an
i64 from either builder family preserves grow-then-freeze: no view can outlive a
reallocation, and no second collection or ownership rule is introduced. Text
counts UTF-8 bytes; typed builders count elements across their existing storage
modes. Checked conversion is necessary even with bounded allocation sizes because
zero-width region elements have no corresponding byte-size bound. Plan 140 owns
the exact length contract. Plan 209 additionally permits by-value reads of an
already-admitted independent Copy element. The value contains no view or owner,
so later growth cannot invalidate it. Reserving the whole builder while the
index evaluates prevents a dangling native selection; detaching only the
completed copy preserves subsequent growth. Text-byte views and view-bearing
or Move element reads still need a separate provenance contract.

## Why recursive heap record builders stop at record/string array elements

The heap `array_builder` accepts Options and dynamic arrays inside its view-free record graph, but
does not introduce arrays whose elements are Options or other arrays. The named evaluator consumer
needs optional fields, arrays of owned strings, and arrays of records that themselves contain those
fields. All use existing compact type representations and the canonical recursive Drop plan.
Making direct `array<string>` a valid record field also makes that record available to the existing
Option, Result, and user-sum payload grammar. This is not a new tagged surface, but it is a newly
reachable Drop composition and therefore belongs in the same implementation proof.

An `array<Option<T>>` or `array<array<T>>` would instead need a new composite-element array type,
element move-out/indexing rules, interface and ABI representation, and generic/pipeline coverage.
Admitting that larger family merely because the words “recursive array” suggest it would violate
compiler-friendly restriction and add an unconsumed second failure domain. The smaller closed
grammar preserves one typed builder and one Drop mechanism. A new array representation requires
a consumer that needs it.

---

## Why process capture bounds each stream and keeps bytes explicit

A child has two independent backpressure channels. One combined stdout-plus-stderr counter would
make a diagnostic budget depend on which pipe the scheduler drained first, and could let a valid
response consume the space needed to explain its failure. `max_capture_bytes(L)` therefore applies
the same explicit `L` to each stream: at most `2L` retained bytes, with exact-limit success and no
partial result after overflow. Unset remains the only unbounded state, while explicit zero means
empty-only; hidden defaults and magic sentinel values stay out of source.

Text and bytes remain separate operations for the same reason `read_file` and byte views are
separate. `run()` promises valid `str` views and rejects malformed UTF-8. `run_bytes()` promises the
same process, timeout, cap, kill, direct-child reap, and ownership behavior but exposes arbitrary
bytes through `slice<u8>`. A flag that changes an accessor's type, silent lossy conversion, or
truncation would create hidden mode or partial success. Two named terminals over one capture engine
keep the type and allocation contract visible.

## Why checked typed byte views do not replace scalar binary accessors

Packed formats and typed storage have different alignment contracts. The
existing `u32_le(off)` family accepts alignment-1 input and decodes one scalar;
pretending it is indexing a `slice<u32>` would invent natural alignment that
the source does not have. Conversely, copying every aligned tensor into typed
storage hides an avoidable allocation and blocks explicit vector loads.

The single bridge is therefore `view_le<T>()`: it checks whole-element length
and natural alignment, requires the named order to be native, and returns
`Option<slice<T>>`. Its inverse `as_bytes()` is total. Both are descriptor-only
views that preserve the source's storage generation and access authority. This
keeps packed decode and aligned typed access as two explicit operations with
one rule each; it does not turn view construction into a promise that an
ordinary consumer loop reaches machine SIMD. Plan 78 records the exact ledger.

Overflow uses the existing `Error.Invalid` category because the requested operation cannot produce
a complete value under its declared bound; it adds no process-specific error model. Timeout remains
distinct and is checked before each poll/read checkpoint and while waiting for the direct child after
pipe EOF. Overflow, timeout, and hard pipe/wait errors signal the owned process group when present,
kill/reap only the direct child, close the capture fds, and discard partial bytes, so failure has one
cleanup shape and never masquerades as a nonzero successful run.

---

## Why HTTP receive limits use two scopes and a reserved code

A reusable client needs a safe default, while one provider operation often knows a smaller response
budget. Keeping both `client.max_response_body_bytes` and
`request.max_response_body_bytes` makes that policy visible at the transport boundary: the request
may narrow but never widen its client. Zero has one meaning at each scope—restore the fixed default
or inherit—so there is no hidden process setting or second client implementation.

The limit must be distinguishable from malformed framing and from an HTTP status, but adding a new
builtin `Error` variant would widen every exhaustive match for one library-specific resource
condition. `Error.Code(-1)` is therefore reserved for this receive limit. Standard errno mapping
publishes non-negative raw codes and HTTP statuses remain response data, so the negative code is
stable without creating a second error type. The HTTP lowering owns its private native sentinel and
converts it before the common errno-status decoder.

The explicit path allocates fixed header and body regions from the protocol allowance and caller's
cap, never from peer-declared framing, and uses one fixed scratch. The bodyless path allocates no body
region. This makes the resource promise mechanically testable: body cap plus cumulative head
allowance plus scratch. The default path keeps its existing one-buffer layout, while a caller asking
for a hard bound accepts the explicit two-region response allocation needed to avoid transient growth.

## Why HTTP streaming is a dependent reader with a consuming SSE transition

A response stream has two owners that cannot be separated: the checked-out connection and the
client pool to which an exactly completed connection may return. Making the stream retain an
inferred shared borrow of its client expresses that relationship without a hidden reference-counted
pool or visible lifetime syntax. Other shared client requests remain legal; moving or dropping the
pool before the stream does not. Drop before exact completion closes immediately and never drains in
the background, so both side effects and latency stay visible. Builtin `Option`/`Result` already have
active-tag Move/Drop and provenance machinery, so the positive carrier grammar contains only bare
streams and finite nesting through those tags. One exhaustive no-wildcard storage-graph classifier
rejects every other edge by default, including user records/sums, anonymous tuples, collections,
boxes, builders, tasks, and captures. This fail-closed rule keeps the client dependency from becoming
an unchecked reachable-field property and makes a future `Ty`/`Scalar` constructor reopen a compiler
tripwire instead of relying on a maintained blacklist.

Raw receive follows the settled I/O rule: a read fills a caller-owned fixed-capacity `buffer`.
De-chunking is protocol mechanism and stays inside `std.http`; body allocation is policy and stays at
the call site. An unset streaming request has no cumulative total cap because it never materializes
the complete body, while a positive `max_response_body_bytes` remains enforceable and is never
silently ignored. This is what allows both large downloads and indefinite event streams without a
second client or a magic larger default. Long life does not mean unbounded work in one operation:
the whole-message chunk-framing counter becomes a replenished per-`read`/`next` allowance, so a
stream can continue indefinitely only by returning bounded progress to its caller.

SSE is a consuming type transition rather than a boolean mode. After `sse()`, raw reads are absent
from the type, so framing bytes and event state cannot be interleaved accidentally. `next` also fills
caller storage and returns three string views into its fresh generation plus one inline Copy retry
value; it does not allocate one owned string per token. ID/retry changes are block-transactional:
control-only blocks commit at their blank line, while a data-bearing block commits only with event
publication. Rolling back the current block on failure preserves an earlier control commit without
advancing the reconnect cursor past an event the caller never received. WHATWG decoding and dispatch
are mechanism. Redirects, media-type/status policy,
reconnect timing, sleep, and `Last-Event-ID` request construction remain caller policy, because an
automatic `EventSource` loop would hide network work and control flow; explicit stream accessors
still expose the latest id/retry state when a control-only block precedes EOF. The same explicit-bound
outcome, `Error.Code(-1)`, covers either a configured cumulative body bound or the selected event
buffer capacity, always without partial publication. A separate per-`next` source-work guard counts
comments, unknown fields, invalid retry lines, and control-only blocks as well as event input; its
fixed slack beyond caller capacity keeps protocol syntax bounded without turning ignored input into
hidden allocation.

---

## Why trusted filesystem access returns a file handle, not a path or directory handle

A canonical pathname is only a string observation. Reopening it would repeat ambient pathname
resolution and lose the directory identities that made the first observation trustworthy.
`fs.open_beneath` therefore performs the no-follow walk and returns the existing owned `reader`
bound to the final descriptor. `fs.create_exclusive_beneath` follows the same rule for the existing
owned `writer`. The proof and the usable capability are one value, with the language's normal Move
and Drop behavior.

The public surface remains deliberately narrower than an `openat` wrapper. A root plus strict
relative path makes containment visible in source, while a public directory-handle type, metadata
reflection, canonicalization, or mode flags would introduce new ownership and policy surfaces before
a consumer establishes them. Two named regular-file constructors also keep input validation and
exclusive output creation explicit; a mode bit that changed the final type or mutation behavior
would hide a material effect.

Descriptor-relative traversal closes ancestor replacement without changing cwd or installing a
global root. The constructor validates both complete strings first, walks with no-follow semantics,
revalidates object identity, and releases all temporary owners on failure. Native failures still use
the one settled `Error` mapping, so the safety boundary does not invent a filesystem-specific error
model.

A caller that must also exclude hard-link aliases uses the separate
`fs.open_beneath_single_link` constructor. That name makes the stronger policy visible at the call
site while leaving ordinary `open_beneath` useful for intentional aliases. The runtime checks
`st_nlink` only from the existing `fstat` of the descriptor it will transfer to the reader; exposing
metadata or asking the caller to inspect and reopen a pathname would split the proof from the usable
capability. The check is point-in-time, not an inode lease: later external linking or mutation stays
outside the constructor's promise.

Private native loading needs a path even after verification has correctly produced a reader. The
staging root is therefore created by the narrow `fs.create_private_temp_dir` constructor, not by a
caller-selected path, environment-sensitive generic temporary helper, native-library shim, or
general directory API. The returned owned absolute string is deliberately compatible with the
existing retained-root file constructors and pathname-only native registries. Random exclusive
claim plus `0700` makes uniqueness and cross-user privacy one visible operation.

Cleanup remains explicit through `fs.remove_empty_dir`: callers remove only the children they own,
then request one non-recursive empty-directory removal. Retained parent/final descriptors close
ancestor and pre-removal identity races, but POSIX Linux/macOS removal still names a directory
entry rather than an open descriptor. The final `AT_REMOVEDIR` syscall is therefore the namespace
linearization point, and the contract does not invent stronger descriptor-bound deletion against a
hostile same-identity process. A new directory-handle type or hidden process registry would add
ownership/global-state machinery without strengthening the supported G1 threat boundary.

---

## The package philosophy

A dependency should be *ordinary source in your tree*, not a resolved artifact. Align's package layer
adds **two path rules and zero new compiler concepts**: a "package" is the module subtree a tool (or a
human) vendors under `pkg/`, and the compiler never learns what one is — resolution, visibility,
effects, escape, and capabilities all carry over from the module system unchanged. Three forces
converge on this:

- **Namespaces must remain real at package boundaries.** A compiler-provided bare type alias cannot
  reserve the same word across every vendored module: that would make ordinary qualified APIs such
  as `pkg.db.Error` impossible even though user types already have canonical module identities.
  Non-entry modules therefore resolve a same-module declaration before a builtin alias. The closed
  explicit table is `core.Error` (always in scope), `crypto.argon2_params` plus the six settled
  `crypto.{rs256,es256,ed25519}_{private,public}_key` spellings (`std.crypto` import), and
  `regex.regex_match` (`std.regex` import). The signature-key entries shipped atomically with the
  asymmetric implementation. The entry namespace
  remains unmangled and rejects a true canonical collision. This preserves one lookup rule and does
  not weaken the no-shadowing rule for values.

- **Nothing hidden, extended to provenance.** The first import segment is a trust tier
  (`core`/`std`/`pkg`/project), so a file's header shows not just *what* it reaches but *whose* code
  it trusts. Import aliases are refused (`import x as y` would hide provenance at the call site), so a
  call stays fully qualified — `pkg.web.get(...)` — and the trust tier is visible at every use, not
  only in the header. Vendoring is literally copying the subtree; there is no source rewriting on
  vendor (hidden magic), no develop-layout vs installed-layout split.
- **Hermetic by construction, no manifest.** The package graph, like M15's unit graph, is discovered
  from imports + the filesystem — `grep 'import pkg\.'` *is* the dependency list, with no manifest to
  drift. One version of a package exists per tree because `pkg/<name>/` can exist once, so the diamond
  problem is resolved by whoever populates the tree, not by a version solver in the compiler; an
  incompatible major version is a new name (`pkg.web2`). Version *selection* is a fetch-tool concern
  that ends before the compiler starts.
- **AI-friendliness as the payoff.** Because dependencies are ordinary, greppable source in the tree,
  the whole dependency closure is in-context and auditable — the maximally AI-friendly shape. The two
  rules that make this safe are pure path checks: the **`internal`** rule lets a package keep
  implementation modules private (without it every module is permanent public API), and **layering**
  (`core → std → pkg → project`) keeps a vendored package from reaching back into the consuming
  project — which would compile in exactly one tree and invert the dependency arrow. One visibility
  model (`pub` + the `internal` path rule) is deliberately the whole story; a second granularity
  (`pub(pkg)`, export lists, re-exports) is the complexity budget Align refuses.

## Why regex is `std.regex`, not language syntax

Regex is useful application machinery, but it does not change Align's grammar, type system, or
optimization model. Making patterns ordinary `str` values and compilation an explicit fallible
operation preserves the language's existing rules: allocation is visible through an owned Move
handle, malformed input is a `Result`, repeated work is avoided by binding and reusing the handle,
and there is no hidden global cache. A regex literal would add lexer/parser/constant-evaluation
surface before any demonstrated need and would create a second way to compile the same pattern.

The engine choice follows the resource-oriented north star: an automata implementation with
predictable worst-case search behavior is preferable to a more expressive backtracking engine whose
runtime may explode on adversarial input. Therefore v1 deliberately excludes backreferences and
look-around, returns byte spans rather than allocating matched strings, and starts with only
compile/is_match/find/find_at. Captures/replacement/split can be added at the library boundary when a
real consumer establishes their ownership and allocation shapes; none requires a language change.

## Why XML validates before exposing a cursor

Cloud storage APIs need XML structure, but not a DOM, DTD, namespace expansion, or a configurable
general-purpose parser. `std.xml` therefore consumes one owned UTF-8 string, validates the complete
XML 1.0 profile, and only then exposes a forward cursor. This keeps malformed service responses at
one `Result` boundary: consumer code never processes a valid prefix before discovering a bad
suffix. Retaining the consumed allocation avoids an implicit copy; lexical names are views into it,
while entity-decoded text and attribute values use owned return types so their copies remain visible.

Rejecting every DOCTYPE and DTD markup declaration, custom/external entity, and processing-instruction form is a
grammar decision rather than a runtime security option. No resolver, catalog, URL, path, or callback
exists, so XXE and exponential entity expansion are closed by construction. Namespace expansion is
also omitted: S3 and Azure consumers match their lexical service element names, while a future
namespace-aware API would require a distinct expanded-name and binding contract. Fixed inclusive
depth and attribute limits make stack and current-tag storage constant without a hidden allocator;
the reader stores no tree or event tape.

## Why asymmetric signature keys are algorithm-specific

The post-`pkg.db` asymmetric crypto extension uses six compiler-provided Move key types rather
than one generic provider handle: private and public types for RS256, ES256, and Ed25519. This
makes algorithm and signing-versus-verification confusion a type error, keeps ownership visible,
and avoids a runtime algorithm selector that would create a second cryptographic paradigm.

Construction is deliberately narrower than a general key-file API. Private keys accept one
bounded canonical unencrypted PKCS#8 v1 `PrivateKeyInfo` version zero in `PRIVATE KEY` PEM, public
keys accept canonical SPKI `PUBLIC KEY` PEM or
already-base64url-decoded JWK components, and sign/verify borrow an exact typed key. Password
callbacks, certificates, OpenSSH/traditional PEM, private JWK, key generation/export, and
provider selection remain outside the surface. `OneAsymmetricKey` and relabeled PKCS#1/SEC1 DER
cannot enter through format auto-detection: the one private path is PKCS#8-specific. Its exact
decoded and canonical-reencoding buffers are explicit secret owners cleansed before free. This keeps file, terminal, environment, and
network access out of crypto parsing and leaves encoding to the existing one
`encoding.base64url_decode` path.

Wire signatures follow the ecosystem formats that consume them: RS256 is PKCS#1 v1.5 with
SHA-256 at modulus width, ES256 is P-256/SHA-256 with exact JOSE `r || s`, and Ed25519 is pure
Ed25519. Separate public functions retain the one-way surface while one payloaded compiler key
kind and one checked runtime shell share the implementation proof. The authoritative exact
surface, validation/error precedence, private-secret cleanup, ABI, resource bounds, and implementation closure matrix are in
`docs/impl/std-design/crypto.md` “Asymmetric signature suite.”

The runtime shell owns one private OpenSSL library context and explicitly loaded built-in default
provider. Exact `provider=default` fetches plus key/operation provider-pointer checks make ambient
configuration unable to substitute the implementation. Ed25519 admission independently performs
canonical RFC 8032 point recovery and small-order rejection because provider `public_check` does not
own that invariant.

OpenSSL's error queue is thread-local ambient state, so every fallible call clears, immediately
drains/classifies, and clears it again. Only a closed input-rejection set becomes `Error.Invalid`;
an empty, unknown, mixed resource, internal, fetch, or unsupported failure becomes opaque
`Error.Code(0)`. This makes stale errors irrelevant and prevents allocation failure from looking
like malformed key data.

The timing boundary is deliberately honest about the borrowed engine. Key parsing, public-point
validation, and provider validation are trusted setup and make no timing promise; exposing them as
a repeated remote oracle is outside the contract. After admission, the signing wrapper never
extracts private components or branches/indexes on their contents, uses only the high-level EVP
signature operation, and relies on the pointer-verified built-in default provider's constant-time
primitive implementation with RSA blinding retained. Signature verification uses public material.
Functional vectors establish cryptographic semantics, while wrapper/API/provider-provenance
inspection — not noisy timing statistics — owns the constant-time boundary.

## Why logging is an explicit Move sink

Logging is application output, so Align makes its policy an ordinary owned value rather than a
process-global singleton. `log.new(writer, minimum)` visibly selects the destination, buffering,
threshold, lifetime, and cleanup owner. Moving the writer into a nominal logger prevents unrelated
code from bypassing the level and first-error state, while the existing handle rules provide
exactly-once Drop without a logging-specific ownership model.

The transfer owns the writer handle, not every descriptor behind it. File writers retain owned-fd
cleanup, standard streams retain their static process-fd borrow, and a logger made from a connection
writer retains the connection-derived region. That distinction prevents the wrapper from laundering
a borrowed descriptor into an owned or static one.

The first release has one operation, `line`, instead of one method per level or a reflection-based
structured-record API. Its explicit `log.level` argument keeps filtering data-driven without adding
dynamic global configuration. `Off` is both the complete disabling threshold and a suppressed
record value. The severity tags have a fixed order, so `enabled` and `line` share one comparison
instead of parallel per-level behavior.

Best effort is compatible with the one `Result` model because failure is deferred, not erased.
`line` retains the first writer status and returns Unit so logging does not add a branch to every
work path. `flush()` is the explicit observation point and maps that same status through std's
existing error table. Retaining the first failure both identifies the original cause and prevents
later writes from turning one broken sink into repeated I/O. A caller that omits the checkpoint
chooses the ordinary writer-Drop behavior, whose cleanup error is already unobservable.

Argument evaluation stays ordinary and eager. A lazy logging closure would introduce a logging-only
evaluation rule and a new capture/effect/ownership surface. `enabled(level)` instead gives callers
one explicit guard when template or builder construction is material. Formatting itself remains the
shipped template/builder path; the logger adds no variadic formatter, reflection, or formatter
registry.

The record transform escapes only backslash, LF, and CR, then appends one LF. This is the smallest
allocation-free rule that makes every completed record one physical line and distinguishes an
escaped line break from literal escape text. It is deliberately not terminal sanitization: tabs,
NUL, bidi controls, and other valid UTF-8 remain data. Security-sensitive output uses an explicit
encoder above the logger instead of silently changing text here.

Time, source location, process/thread identity, fields, JSON, rotation, file opening, dynamic
threshold mutation, asynchronous queues, and fatal behavior are absent for the same reason: each
would add an effect, allocation, ambient input, or policy that the caller did not spell. They can be
ordinary packages or explicit values if real consumers establish their contracts. The complete
surface and closure matrix are in `impl/std-design/log.md`.

## Why `core.codec` validates one canonical envelope before exposing views

The columnar format has two jobs that must not be confused. Its metadata makes one batch
self-describing enough to inspect; its child buffers keep ordinary numeric work on an
optimizer-visible typed-column path without per-element runtime calls. `ALNCOL01` therefore owns a
small fixed envelope while deliberately reusing Arrow's non-null physical layouts for `i64`, `f64`,
bit-packed bool, and 32-bit-offset UTF-8. Reusing the buffers allows later explicit adapters without
importing Arrow IPC's FlatBuffers schema, stream framing, nullable/nested type system, or
compatibility policy into the language core.

Validation is a one-time capability transition. Before `codec.open` returns, it proves every width,
offset, order, padding byte, unique name, bool tail bit, string offset, and UTF-8 range. The returned
batch is a Copy view tied to the input's region and storage generation, so the borrow checker—not a
second checksum or reparse—keeps those facts true. Every kind projects to one symmetric typed column
view whose `at` lowers to visible alignment-1 byte/bit/offset operations. This keeps validity
independent of `buffer`'s byte-aligned storage instead of overstating typed-pointer alignment. A
permissive decoder would
destroy the one-semantic-value/one-byte-value property and move uncertainty into every accessor, so
v1 rejects unknown flags, tags, gaps, nonzero padding, and trailing bytes.

The explicit Move encoder is the allocation home. Its `put_*` calls copy because retaining an
unbounded sequence of borrowed column regions would require runtime-changing lifetime facts on the
receiver. Each put first proves its complete prospective change, then commits atomically; a caller
can handle `Error.Invalid` and keep using the same encoder without hidden partial state. `finish`
consumes that one owner into `buffer`, preserving the existing ownership and hard-OOM models. A
compile-time reflected `soa<T>` codec, variadic columns, and a generic dynamic value were rejected:
each adds a second schema or generic mechanism before `pkg.frame` establishes a real need.

Allocation-free duplicate checking is deliberately capped at 1024 columns. The decoder uses two
fixed `[u16; 1024]` stack arrays and ten stable merge passes, bounding the full-size case at 9,217
lexicographic comparisons; the encoder keeps a sorted name index and rejects the next column before
mutation. Nullability is deferred as one whole decision.
Arrow validity bitmaps, source `Option` columns,
typed accessors, and encoder inputs must arrive together; accepting a bitmap flag now without that
Cartesian contract would create unreadable states. The same rule keeps nested types, dictionary
encoding, IPC, compression, streaming, and RPC out of v1. Exact bytes and the closure matrix are in
`impl/core-design/codec.md`.

## Why `pkg.frame` returns row ordinals instead of owning another frame

The codec batch already owns canonical dynamic metadata and typed zero-copy projections. Wrapping
it in a second `Frame` would duplicate schema identity, kind validation, ownership, and lifetime
rules before a consumer demonstrates any additional capability. Selecting columns also stays an
explicit caller operation: `find` followed by one typed projection makes missing-column and
wrong-kind policy visible instead of moving it behind a dynamic join API.

The first relational primitive therefore consumes two exact typed columns and returns an ordinary
`array<RowPair>`. Ordinals are sufficient for explicit gather operations, retain no input region,
and flow through the existing array pipeline without a query-plan value or materialized-column
copy. The right side is fixed as the build side and output is left-major/right-ascending, so
duplicate order does not depend on cardinality heuristics, allocator state, or hash iteration.

The explicit inclusive `max_pairs` makes duplicate fanout and output allocation visible. Counting
before one exact output allocation preserves all-or-nothing publication; a negative limit is
distinguished from an otherwise valid join that exceeds its result or right-index representability
bound. I64 and byte-exact str
reuse the settled equality/hash families. Bool's two buckets have no demonstrated consumer, while
f64 requires a separate `-0.0`/NaN hash-canonicalization decision, so neither is admitted by
analogy. The complete contract and implementation closure matrix are in
`impl/pkg-design/frame.md`.

## Why BLAKE3 has a separate native archive member

The one-shot BLAKE3 digest follows the existing byte-view and owned-array contract. Its dedicated native archive member keeps the provider independent of OpenSSL and of programs that never use the digest. [Provider and distribution contract](impl/264-std-crypto-blake3.md).

## Why `pkg.auth` is protocol assembly, not another crypto or identity system

The sensitive primitives already have one owner in `std.crypto`: OS entropy, HMAC-SHA256,
Argon2id, and constant-time comparison. JWT and password storage still invite repeated
protocol-level mistakes—algorithm confusion, padded or alternate encodings, unauthenticated JSON
parsing, unbounded stored work factors, and ad hoc PHC spellings—so `pkg.auth` owns exactly that
assembly. Adding native JWT/PHC entry points would duplicate validation and cleanup across the
package/compiler/runtime boundary without improving the cryptographic trust surface.

Time and resource policy stay visible at the call site. JWT verification takes `now_ns` instead of
reading a clock, and password verification takes an `Argon2Policy` interpreted as three inclusive
maximum costs before it performs a KDF. Hash creation uses the same record as exact parameters;
there is deliberately no recommended default hidden in library code. The session-token operation is
fixed at 256 random bits because allowing a caller to select a weaker token length adds no useful
authentication policy.

The shared `json.doc` parser currently has two documented RFC 8259 leniencies: unescaped C0 bytes
inside strings and leading-zero numbers. Auth cannot sign or return those spellings as valid JSON.
One allocation-free package lexical pass rejects exactly those forms before the shared parser owns
the remaining grammar; changing only auth does not fork JSON semantics or silently tighten every
existing JSON consumer.

Claims remain bounded JSON text and a verified token returns those exact bytes. The package does
not infer issuer, audience, roles, cookies, storage, rotation, or revocation. Likewise, canonical
Argon2id PHC owns no password rules, pepper, automatic rehash, or user database. These are
application decisions, not alternate modes inside one auth helper. Ordinary borrowed byte inputs
and owned string results also preserve the existing ownership model; V1 states the current lack of
zeroizing string/buffer Drop instead of inventing a package-local secret type. Exact format,
precedence, allocation, and closure rules are in `impl/pkg-design/auth.md`.

Compilation-unit capability collection is module-wide, not call-reachability-based. Consequently a
session-token-only `pkg.auth` consumer still retains the module's HMAC/Argon2 capability and
libcrypto. The design records that existing cost explicitly instead of promising per-function
linking that the current whole/per-unit machinery does not provide.

## Why `pkg.kv` is a typed RESP2 client, not a generic Redis protocol API

One Redis connection carries a sequential byte stream, so a generic command/reply escape hatch
would let an incomplete nested reply silently desynchronize every later operation. The accepted
design instead admits only `GET`, `SET`, and one-key `DEL`, each with a closed reply shape. An opaque Move
client and call-bounded `borrow mut` make one request/one reply the only concurrency model. A
transport failure, oversized response, or reply whose framing cannot be proved complete retires the
client before returning; only a complete bounded grammar-valid Simple Error payload (NUL/invalid
UTF-8 admitted, CR/LF excluded, exact CRLF terminator) or complete GET text payload that fails UTF-8
decoding leaves the stream synchronized and reusable. A Simple Error CR/LF violation is `Protocol`
and retires the client. Grammar, cap, framing, and same-read trailing validation finish before UTF-8
selects owned `Server` versus reusable `Decode`.

Endpoint, timeout, memory, condition, and expiry policy stay visible at the call site. `connect`
takes an explicit host, port, per-address connect timeout, socket I/O timeout, and inclusive reply
cap. `SET` takes a closed `Always` / `IfAbsent` / `IfPresent` condition and an optional positive
nanosecond duration converted upward to Redis `PX` milliseconds. This is enough for the first
`pkg.auth` session-store consumer: `IfAbsent` supplies an atomic token-collision check,
`IfPresent` avoids resurrecting a revoked or expired session, explicit expiry gives server-owned
retention, and one-key `DEL` supplies revocation. No client clock, retry, redirect, credential,
database, pooling, transaction, script, pub/sub, or ambient configuration is implied.

That visibility requires the existing timeout substrate to honor what the caller wrote. A positive
connect attempt therefore uses monotonic start-plus-budget arithmetic rather than an overflowable
absolute deadline, checks both nonblocking installation and blocking restoration, closes and
continues on either failure, rounds a remaining wait upward to milliseconds, and rechecks an early
zero from `poll`; an immediate/readiness result wins the logical deadline race. A nonzero resolver
result maps `EAI_NONAME`/`EAI_NODATA` to `Io(Invalid)` and every other EAI through the shipped
magnitude encoding to `Io(Code)`, leaving null output and attempting no socket. Only after successful
resolution is order preserved, with first success and last attempted failure. Failure to install
either I/O timeout after selection retires/closes the unpublished connection rather than trying
another address; send failure may have changed receive before close. Positive socket
I/O timeouts round upward to normalized microseconds. This repair is a prerequisite shared by
existing `std.net`/`std.http`; the same poll conversion and start/budget rule closes the complete
positive-i64 range for `process.command` without changing its timeout-wins checkpoint order. It is
not package-local policy or a claim that kernel scheduling supplies a strict wall-clock return.

RESP framing and validation remain ordinary package source. The only runtime addition is the
now-active generic package-internal row for checked receive/send timeout installation. A non-null
compatible caller must hold one live/unfreed connection exclusively with no live reader/writer shell
derived from it and no other value retaining one at entry, and no read/write/configure/
reader-or-writer construction/free/Drop overlap. From entry `{R0,S0}`, receive failure retains both
states, send failure leaves `{T,S0}`, and success leaves `{T,T}`; the row does not roll back or close. Either option failure
requires caller retirement, forbids later read/write/configuration/reader-or-writer construction/
retry, and requires one later free/Drop. Success may construct derived shells, but another timeout
call requires all such shells and retaining values to Drop first; the package calls before shell
construction and closes its fresh unpublished connection on failure. The compiler knows its
physical symbol for typed ABI compatibility, collision, and reachability, but it is not a language
builtin or HIR/MIR operation. Package source explicitly
decodes the shared native-status table because ordinary extern calls do not receive builtin MIR
decoding automatically. Its internal modules import `std.process`; impossible
status/count/view-length/view-pointer/output products reach the existing
`ProcessAbort` capability before parsing or publication. A malformed private resource record is
also an internal invariant violation rather than a `Closed` producer: every operation and Drop
reaches `ProcessAbort` before native I/O or untrusted pointer access. SIGPIPE
safety is instead repaired in the existing connection-derived writer, so every `std.net` consumer
benefits and `pkg.kv` does not create a second byte-write path. Slice and builder writer overloads
converge on it. Its private socket sink selects
`MSG_NOSIGNAL` or checked `SO_NOSIGPIPE`; file and standard-stream writers remain unchanged. This
keeps Redis parsing out of the runtime, adds no language operation or public network surface, and
changes no existing writer ABI identity.

GET values and server errors are ordinary owned strings; keys and SET values are borrowed only for
their synchronous write. No reply or scratch view escapes, and the configured response cap bounds
the only value-sized receive allocation. Empty owned results use canonical `{null, 0}` without a
final buffer; nonempty results allocate one. V1 deliberately stays on plaintext RESP2 with no protocol
negotiation or TLS. The exact accepted contract, byte grammar, error precedence, runtime
ABI delta, and implementation closure matrix are in `impl/pkg-design/kv.md`. Its first independent
review reopened the timeout/native/cache axes, and the fresh complete review found four remaining
raw-view, source-reachable-lifecycle, resolver, and RESP-grammar gaps. The next complete review found
two P3 consistency gaps in the timeout action lists and malformed-state error partition; the
following review found one remaining P2 in the pre-existing-derived-shell entry state, and its
repair review found one P3 in the recursively reachable reader/writer/logger carrier owner graph.
A fresh complete review accepted the fifth repair with no P0–P3 finding; implementation then
followed the recorded prerequisite order and activated the package and checked timeout row together.

## Fused aggregation on SoA columns

Reading one key per row lets all requested sums, counts and extrema share the
same group lookup. The operation captures the SoA descriptor once. Its length
sizes each independent output and its field layout selects the source columns.
String key bytes retain the lifetime of their original payloads. [Plan263](impl/263-soa-fused-group-aggregates.md)

## Why `pkg.csv` decodes directly to typed SoA instead of exposing a parser object

CSV is useful here when it becomes columns without creating a second dynamic value model. The
expected `soa<R>` type is the schema: absent headers map exact declaration order, while present
headers provide one bounded byte-exact projection. A parser object, dynamic row map, iterator, or
row-major intermediate would add hidden allocation and lifetime states and would make the common
path pay for a representation the data-oriented pipeline immediately discards.

The caller therefore supplies every policy that changes interpretation: header presence, CRLF or
LF, destination arena, and an inclusive row bound. The package does not infer a dialect from data,
the platform, a MIME header, or locale. Its RFC 4180 quote/record model is strict enough to make
width and error precedence deterministic, but admits UTF-8, NUL, quoted line breaks, and the common
explicit LF form. The declared record fixes every scalar conversion. Extra named columns are
grammar-validated but never converted, so wide inputs can be projected without reflection.

After one raw-ABI UTF-8 prevalidation, two decode passes preserve failure atomicity and the physical
result shape. The first validates the whole successful document and exact layout without allocating.
Zero rows return canonical `{null, 0}`; for nonempty output the second allocates one arena block and writes declaration-order columns
directly. Clean text remains a view into the input; only doubled-
quote fields need normalized bytes, which live in the same block. This makes input and arena
lifetimes visible in the result type while avoiding per-field strings, an AoS staging table, and a
transpose. Streaming needs a different chunk/view lifetime and is therefore a later capability,
not an overload of this materializer.

An owned `string` supplied where `input: str` is expected uses the existing path-local synthetic
owner. A string-bearing result carries that owner at `Frame` through all value-producing control
forms, so zero-copy columns cannot outlive a temporary. Descriptor uniqueness is already proved by
record formation and checked emission. The runtime therefore validates and hashes every descriptor
name once to authenticate the pinned `name_hash` field, relies on the same invariant from an
exact-compatible unsafe caller, and performs no
uncapped pairwise descriptor scan; bounded Present-header lookup supplies the work ceiling.

The decoder is Pure for sequential use, but every call carries an explicit destination `region`.
Because that capability is non-Send independently of effect, neither a `spawn` nor `par_map` worker
may receive it directly or through a captured function value that calls the decoder. The shared
parallel-worker provenance gate follows nested callable environments and helper transfer summaries,
and rejects before a worker, MIR, generated identity, runtime call, or allocation is published.

The checked `CsvDecode` operation and reserved A123 runtime row must activate together with the
canonical package schema. That boundary keeps CSV semantics in checked HIR/MIR while making LLVM a
pure descriptor-and-call lowering. The generic wrapper's abstract check uses the existing symbolic
SoA parameter form and discards it; concrete rechecking alone produces the schema descriptor and
emitted operation. CSV admits the whole existing `SoaPlain` domain because AoS layout annotations
and schema width do not affect its SoA columns; the 1024 cap belongs only to a physical Present
header. The design contract, exact lexical conversions, ABI record, and
closure matrix are in `impl/pkg-design/csv.md`.

## Why `pkg.ws` is an Upgrade route instead of another server

WebSocket begins as HTTP and is commonly deployed beside ordinary endpoints on the same port. A
second `serve`, router, middleware stack, listener policy, or worker pool would duplicate exactly
the ownership that `pkg.web` already makes explicit. V1 therefore adds one third handler kind to
the ordinary Copy route table: middleware and radix dispatch run first, then a protocol prepare
function either rejects through normal HTTP or publishes one upgraded byte transport to its pump.
REST, SSE, and WebSocket continue to use one `pkg.web.serve(..., workers)` call and the same visible
`SO_REUSEPORT` concurrency choice.

The shared layer stops at protocol-neutral ownership transfer. `http_upgrade` means only that a
validated residual-free HTTP/1.1 101 with syntactically complete response headers moved the
accepted fd out of the request context. A readiness bit lets protocol prepare reject HTTP/1.0 or
co-read residual bytes through the ordinary 400 path before accept work, while the transfer repeats
both checks. The lower seam computes a checked exact response-head length, allocates that one head
and the handle shell before fd transfer, and makes their overlap with builder-owned strings visible.
Its query ABIs hard-abort detectable malformed context/view shapes before safe formation and token
bytes before scanning rather than aliasing zero/false, and
its reused LLVM shapes retain their existing empty curated attribute sets. It exposes exact buffered
reads, write-all, one cumulative monotonic deadline, shutdown, and close-only Drop, but no raw fd, socket
conversion, parser, or address. Its carrier is narrower than an ordinary resource: the pump owns it
locally and may call borrowed helpers, but cannot hide it in data, a closure, a task, parallel work,
an extern, or a return. The spent context remains alive beside it so request views stay valid for
the pump exactly as they do for HTTP streaming. A spent handle rejects read/write/deadline without
I/O and keeps shutdown idempotent. Linux uses `MSG_NOSIGNAL`; macOS/iOS checks `SO_NOSIGPIPE`
before request read/context publication and closes once with a mapped accept error on failure.

`pkg.ws` owns everything that gives the bytes WebSocket meaning: a Pure pre-bind protocol-list
validator, header token validation, canonical
key/version proof, server-order subprotocol choice, masking, minimal frame lengths, fragmentation,
message bounds, a fixed per-call frame-work allowance, UTF-8, automatic Ping/Pong, and closing
handshake. The fixed SHA-1 calculation is a
private accept-proof helper rather than a new public crypto algorithm. Receive handles control
frames inside one call until it can return a complete owned Text/Binary message or Close, avoiding a
hidden sidecar or connection registry. A client-only 1010 Close receives an empty acknowledgment;
all other accepted peer Close payloads are echoed. The allocation contract counts scratch, shell
budget, simultaneous growth, and Text staging/result rather than only retained payload. Sends copy a payload up to 16384 bytes to
write it together with its header, because the second system call and TCP segment cost more than the
copy, and borrow a longer one; server Close takes an
explicit cumulative deadline and waits for peer Close without resetting its budget rather than
pretending an immediate TCP close completed the protocol. The exact contract and closure matrix are
in `impl/pkg-design/ws.md`.

## Why tests are Result blocks run in separate processes

An Align test reuses the language's one error model. Its body is a compiler-private
`fn() -> Result<(), Error>` with a documented successful tail, so helpers return Result, `?`
propagates, Err fails, and ordinary cleanup runs. Assertions are explicit `core.test` operations;
there is no exception, panic-catching framework, boolean-returning second dialect, or hidden global
registry.

The ordinary parser's final-expression rule remains unchanged. Test-context sema treats an exact
final assertion as a statement only at root completion or when its enclosing block/control is
structurally a statement; every Value edge, including expected Unit, rejects. This preserves the one
statement-only assertion form without requiring a dummy trailing expression or inventing a
parser-only assertion node.

The declaration is not an ordinary named function. It has no parameters, visibility, callable
identity, or interface entry because production code must not acquire a test-only dependency.
Normal semantic formation closes and freezes the complete production program first. Test checking
then appends roots plus every test-generated helper, monomorph, type, descriptor, and capability to
a separate overlay. Normal commands validate the partition and consume only the frozen prefix,
while test mode combines both. This boundary preserves production ids and bytes instead of trying
to discard only visibly tagged root functions after they have already influenced shared tables.
Codegen/cache identity projects that prefix without source spans: diagnostics and located output
retain current offsets, while an earlier test edit cannot perturb production objects. The projection
still encodes each expression's ownership fact in structural order and every semantic descriptor
field, so span erasure cannot merge different cleanup or static-artifact meaning. Test mode has a
separate cache identity and links the explicit import closure once. Database descriptors are not an
overlay exception requiring a second preparation workflow: their constructors remain ordinary
named top-level descriptor functions formed in the prefix, and tests reuse that metadata offline.
The prefix selector is exercised across one-shot/watch, whole/per-unit, ThinLTO, and PGO modes.
Before test artifact work, the combined-view validator rejects every catalog-reachable
`ProcessCommand` through direct, imported, function-value, lifted, and concrete-monomorph edges.
This keeps the first capability honest about descendant containment without adding a hidden
sentinel/status protocol to `std.process`; unreachable production command helpers and all
production artifacts remain unchanged. The same exhaustiveness audit makes `align-repl` reject a
test-bearing submitted entry transactionally, and an implicit entry `main` rejects against an
imported declared `main` before catalog construction.

Each catalog row runs that same immutable artifact in a fresh process group. Process isolation is
the smallest boundary that contains a hard error, abort, exec, exit, or native crash without adding
unwinding to the language. A compiler-owned completion record means an early exit zero cannot
masquerade as a returned Ok. A fixed launch/acknowledgement exchange distinguishes harness setup
from user termination, and one deadline covers both states through cleanup. The parent control and
capture endpoints are nonblocking, so an acknowledgement or short output without completion returns
to poll instead of stalling that deadline. The driver snapshots one native suite cwd after CLI
validation. Every spawn installs it, replaces fd 0/1/2/3, and closes fd 4 and above, making child
cwd and descriptor visibility independent of later embedding-thread mutations. One dedicated runner
state machine owns signals, polling, capture, and wait status: every terminal path keeps the leader
unreaped while it signals the pinned group and then the direct PID, then reaps only its direct child
and continues only after cleanup succeeds. The direct target also closes a leader that left the
verified group. A second control drain after non-reaping terminal observation closes the fast-exit
race between completion send and status observation. Descendants are signalled but not reaped by
this parent. A scoped process-global controller owns SIGHUP, SIGINT, SIGQUIT, and SIGTERM from child
acquisition through summary publication. Returning error paths restore prior handlers; terminal
suite paths retain the controller, block and recheck those signals after the last write, then exit
directly. One lock-free `Idle/Writing/Selected/WritingPending` state prevents any new raw output
syscall after selection while preserving only an already-started syscall's prefix. Each handler
saves and restores the interrupted thread's exact `errno` around arbitration and self-pipe work.
The final guard
uses raw `_exit(128 + signal)`, so SIGHUP/SIGINT/SIGQUIT/SIGTERM are observed as numeric
129/130/131/143 `WIFEXITED` statuses, never as re-raised `WIFSIGNALED` termination. A prior ignored
or custom handler therefore cannot change a published terminal result.

The test artifact also has one entry and one child-control boundary. Its generated harness alone
owns literal `main`; every source-main ABI uses the existing encoded private identity and loses its
ordinary production wrapper. Four exact unkeyed runtime functions own launch receive, fd
close-on-exec, acknowledgement, and completion encoding/send, while the driver implements the
independent peer codecs. Target/profile/runtime LTO reach unit and harness objects; jobs, cache
statistics, timeout, and capture bounds each stop at their named scheduling, diagnostic, or runner
consumer.
After link, every whole/per-unit/harness build-stage owner completes normal cleanup before
signal-controller acquisition. Only the final executable stage enters the runner, because a raw
terminal exit cannot run Rust destructors for any build owner left alive.

Capture moves from a live row to an immutable quiesced row after child cleanup. A pass consumes and
discards it; a failure retains it through the last direct reporting write and only then releases it.
This makes a thousand passing tests produce the same one-line result as one passing test, without
sacrificing the diagnostic bytes at the failure site. Terse success is therefore part of the runner
contract, not an optional CI convention layered over an inherently noisy tool.
Repository owner and CI commands preserve the same property with the existing quiet wrapper:
success is phase/aggregate summaries, while failure or interruption replays the captured diagnostic
log without changing selection or verdict.

## Why HTML escaping accepts text

HTML escaping substitutes five ASCII characters and copies every other byte.
It cannot turn arbitrary binary input into a valid owned `string`. Its input is
therefore `str`, with the ordinary owned-string borrow; bytes cross the existing
explicit fallible `.as_str()` boundary first. Independent native UTF-8 admission
preserves the invariant for incompatible callers before output allocation.
Other byte encoders produce ASCII or explicitly replace invalid UTF-8 and keep
their byte domain. No second text conversion or error model is needed.

## Why an HTML builder is opaque

An escape-by-default API cannot hand callers an ordinary `builder`. That would leave
`builder.write` as an unlabelled unescaped path and make the safety rule a convention rather than a
type boundary. `pkg.template` therefore owns one opaque Move builder. Its ordinary `write` applies
the single five-entity table already owned by `encoding.html_escape`; `raw` is the only public
unescaped append and makes trust visible in source. The consuming `to_string` keeps the existing
builder ownership model and transfers the payload instead of inventing a second string assembly
path.

Opacity is also the native safety boundary. The resource owns a separately allocated shell and an
optional disjoint allocator-compatible UTF-8 payload; exact-compatible calls hold exclusive shell
access and reject detectable state, input UTF-8, and input-alias defects before mutation, and the
finisher validates the payload before publication. Canonical empty
state has no retained capacity, so zero-copy finish has one unambiguous null/zero result. The
existing recursive resource carrier is preserved, including source-formed fixed arrays of Move
records and generic interface reconstruction, instead of creating a template-specific restriction.

The package name also exposes why `template` is a contextual word rather than a globally forbidden
identifier: it retains its syntax meaning at expression head only when followed by a string, while a
noninitial dotted `pkg.template` path segment is unambiguous. This narrowly admits the planned
package without allowing bare keyword declarations or loosening any other keyword.

Five-entity escaping has a deliberately narrow promise: HTML element text and complete contents of
an already-quoted attribute. It is not a parser or a policy for URL schemes, event handlers, CSS,
JavaScript, comments, or constructed tag/attribute names. An API that inferred those contexts from
append history would add a second template language and still fail on semantic sublanguages. Those
domains stay explicit and consumer-driven.

---

## In one sentence

Align is a data-oriented language that aligns human intent, AI generation, compiler optimization, and modern hardware.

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

### Incremental SHA-256

Large-file hashing needs bounded retained state, not an input-sized concatenation.
One `crypto.digest` Move owner exposes explicit creation, nonretaining updates,
and consuming finalization. Existing exclusive-borrow and recursive cleanup
machinery owns the lifecycle; SHA-256 stays in the existing EVP engine. Its
failure model matches the total-or-abort one-shot digest, without adding a second
recoverable crypto error model. Exact surfaces and closure: plan 41.

### Owned host observations

`std.os` owns OS identity observations; application packages own interpretation and
schema digests. `os.host` returns an ordinary owned record because no ongoing native
resource or inspection lifetime exists. Preserve uname bytes as strict UTF-8 text,
keep unavailable optional facts absent, and separate online logical CPU observations
from process parallelism sizing. No distribution parsing or CPU-name inference is
hidden in this boundary. [Plan 42](impl/42-host-observation-plan.md) fixes the exact schema.

### Ordinary directory observations

`fs.create_dir` and fallible `fs.is_dir` complete the general path API independently
of retained raw-name traversal. Preserve ordinary symlink resolution and native
umask semantics. A successful non-directory observation is false; failed metadata
is Error. This distinction supports useful diagnostics without pretending that a
type check proves write authority. [Plan 43](impl/43-ordinary-directory-plan.md)
owns the exact contract and verification.

## Move-element views preserve ownership in the collection

Plan 44 separates view formation from value-read admission. A Copy slice header
can address a Move record or owned string without transferring it. Existing
field projection and shared-call places supply the usable consumers; no reference
type or implicit clone is introduced. Header reservations protect delayed call
addressing, while returned-view facts retain the backing owner independently.

Fixed owned-string arrays complete the same collection ownership model. Their earlier refusal
was caused by missing element transfer/Drop, not a second text representation. Inline headers
need no outer allocation; each explicit String producer keeps its existing allocation contract.
Recursive cleanup and staging must land together with formation, so a partial constructor never
publishes an owner without its cleanup proof. Indexed/range views retain the payload release owner
beside fixed backing storage: replacing the headers releases old bytes even though the inline
storage survives. [Plan164](impl/164-fixed-owned-string-arrays.md) owns this Category A completion.

[Plan165](impl/165-fixed-dynamic-array-elements.md) applies the same lifecycle to ordinary owned
dynamic-array headers in fixed storage. Contained allocations move with the value while actual
borrowed contents retain their input lifetimes. Fixed backing and inner payload release are separate
identities: a stable inline address cannot keep a replaced heap buffer alive. Shared indexed calls
inspect the existing header in place after the same reservation and bounds proof; no general
reference or nested dynamic-array representation is introduced.

### Directory watches

A [watcher](impl/277-fs-watch.md) observes the same directory after a rename.
Linux inotify and macOS kqueue expose different detail and may coalesce events.
Comparing immediate children gives both systems the same raw-name semantics.
A periodic scan observes persistent content changes even when the platform
sends no directory notification. Blocking next keeps scheduling explicit.
Applications that require a complete change log must provide their own journal.

### Retained raw filesystem boundary

Retained descriptors separate directory identity from mutable path names. Raw owned
basenames preserve the complete namespace without imposing application sorting,
evidence or traversal policy. Independent cursor ownership avoids shared enumeration
position and keeps entry storage independent from stream lifetime. Descriptor
observations and mode changes stay explicit; metadata does not flush a writer.
Create failure never performs a racy rollback unlink. The exact nineteen-operation
contract and hostile-mutation limits are in [plan 45](impl/45-retained-byte-tree-plan.md).

The advisory `directory.available_space()` observation keeps the same retained
identity without reopening a pathname. Native available bytes give applications
an input for their own reserve/admission policy; quotas, reservation and write
success remain separate. A checked Copy count needs no new owner or allocation.
[Plan 162](impl/162-retained-directory-available-space.md) fixes the boundary.

### Process authority without application supervision

R65's [final capability design](impl/50-r65-process-capability-handoff.md) keeps
native observations and authority in std while application Align code composes
fair draining, hashing, resource limits, cancellation and cleanup. WNOWAIT status
and wait4 reap are separate so a terminated session leader retains group identity
until its caller deliberately releases it. A typed termination avoids exit/signal
collisions; positional reads and output buffers make copying explicit.

Sealed storage is a filesystem capability, executable selection a process
capability, and the existing external sandbox remains application policy. The
Linux child_scope explicitly reserves process-wide creation/reaping and enables
subreaping; kernel ECHILD under that exclusion proves complete absence. It adds
no hidden init or helper process. Its global restriction is explicit and checked,
like the signal lease, rather than hidden in runtime initialization. Native Mac
process workflows remain supported; Linux-only kernel guarantees have a stated
unsupported-host result instead of an administrator-service prerequisite. This
supersedes the earlier extra PID-namespace/init proposal and its unnecessary
bootstrap/deployment obligations. The design and independent-review corrections are complete; implementation follows plans 49–50.

## Client admission and initializer order

Record construction evaluates source expressions in written order and only then arranges their
values in declaration order. Existing local ownership and cleanup implement these snapshots;
layout cannot silently reorder a clone after the move of its source. Shared optional commands
reuse the same read-only payload projection as other admitted handles. JSON encoding reads that
projection and keeps its independently owned output.

Ordinary-path `fs.open_regular` complements the strict retained-root constructors: it preserves
ordinary symlinks/dot paths while binding regular-file admission to the returned descriptor.
Nonblocking open precedes descriptor metadata so a FIFO cannot wait for a writer first.
The filesystem operation supplies safe fd ownership; application command policy remains in Align.
See [plan 58](impl/58-r84-r88-client-batch-plan.md).

### JSON field sources (AM-R11)

A stable field's JSON schema and ownership are properties of the selected value,
not its spelling as a whole local. Plan227 carries one canonical local-plus-field
path through schema construction and independent checked-HIR validation. Existing
borrowed reads preserve its address, while the eager limit retains the existing
conservative root reservation. This removes the consumer's field-moving workaround
without adding a wrapper allocation, temporary owner or new schema family.

### Indexed JSON records (V010)

An index can have side effects. Repeating it in each encoder field could read
different records. [Plan272](impl/272-indexed-json-records.md) evaluates it
once at an ordinary call boundary, before the optional byte limit. The callee
encodes its named parameter using Plan227. The call preserves the shared
reservation for a Move record and captures the current value of a Copy record.

### JSON owned-record array decoding (R133)

Root position adds no ownership distinction to an accepted V4 record graph.
Plan188 admits the existing inferred `json.decode` operation for `array<R>`;
each row individually owns its reachable strings/arrays. Plan193 preserves borrowed
text lifetimes for mixed rows; fully owned rows remain independent of input and arena.
The explicit Record/Array IR kind authenticates the result and output storage.
Full array grammar precedes decoded allocation, partial failures clean every owner,
and indexed views retain the array and borrowed-text lifetimes. SoA/scanner admission
remains unchanged.

### JSON owned-string array decoding (V005)

A root array of owned strings already has a complete language representation and
recursive Drop. Requiring a wrapper record adds no ownership evidence. Plan183
therefore admits the root using the same string parser and RAII staging list as
an owned record field. The root delays header publication until trailing-input
validation succeeds. Ownership-directed materialization remains explicit in
`array<string>` and `json.decode`; no input/arena view or implicit wrapper is
introduced. Plan188 closes the separate owned-record AoS decoder.

For a borrowed `array<str>` root, Plan262 reuses the scalar-array field parser.
The array owns the headers. Their lifetime and the lifetime of the text they
reference are independent: dropping the headers leaves clean input text and
arena-decoded bytes available to previously extracted views.

### JSON owned-string root decoding

A standalone `string` has the same independent owner as each Plan183 array
element. Plan203 admits it through the existing scalar decoder without an
implicit wrapper, array spine or new ownership rule. Clean text is copied and
escaped text is materialized into one owned payload; EOF validation precedes
header publication and a failed trailing check releases the unpublished owner.
This composes existing String/Result transfer and Drop while keeping borrowed
`str` roots outside the admitted surface.

### JSON dynamic-array root composition (R87)

A value already encodable as an array field retains that grammar at the root.
Requiring a wrapper exposes an accidental compiler boundary to Human and AI
without improving Compiler or Hardware reasoning. Both encoders therefore borrow
the existing array and reuse the same static schema and runtime writer, producing
one independently owned result. No hidden clone or alternate JSON API is added.
[Plan 59](impl/59-json-array-root-composition-plan.md) fixes this owner-approved
capability; unsupported element shapes and decode ownership remain unchanged.

## Explicit scalar inspection and constructor capacity

Plan 65 supplies float bit inspection directly as Pure numeric operations;
constructing a buffer to reinterpret one scalar obscures the operation and adds
unnecessary allocation. Integer masks drive diagnostic precision only, never a
new arithmetic or optimizer assumption.

`buffer.filled(length, value)` provides initialized bytes with one payload
acquisition and linear initialization. It promises neither exact allocator
capacity nor constant-time zeroing. Existing `buffer(capacity)` stays a
best-effort empty read window. `array_builder` capacity overloads reserve storage
without creating initialized elements, for both heap and explicit region modes.
They preserve heap transfer and region compaction at freeze. New guaranteed
materializers use terminal allocation failure, matching core's existing model.

## Explicit buffer payload alignment

Plan 131 selects alignment at buffer construction through an optional
integer argument on both constructors. The owner retains this property through
growth and transfer; the handle's local slot cannot confer it. Reusing align(N)
on arbitrary buffer bindings would require a hidden reallocation/copy or
initializer-shape exceptions, so its existing storage meaning remains. A single
storage owner also adopts ordinary Vec-producing results without copying and
frees every allocation with its original layout. Capacity remains a read-window
observation; alignment does not promise residency, speed or recoverable OOM.

## Recoverable buffer construction

Plan 135 uses explicit `buffer.try_new` and `buffer.try_filled` with the existing
`Result<buffer, Error>` model. Capacity observation alone cannot report a failed
handle allocation; both payload and handle acquisition therefore belong to one
fallible publication boundary. Alignment and page-policy admission precede size admission,
invalid input returns Invalid, and allocator refusal returns Code(ENOMEM).
A failed handle acquisition releases its payload before returning Err. The
successful owner uses ordinary buffer cleanup and alignment, with exact initial
read-window capacity. Existing constructors and later growth retain their
policies. This admits bounded windows without claiming physical-memory residency
or catching process termination. No new error type, unwinding or allocator
configuration is introduced.

## Explicit buffer page preference

Plan 161 makes page preference an ordinary trailing enum argument on all four
constructors. Measured benefits depend on the workload and pointer placement;
Default therefore retains its allocation path. PreferHuge is portable source
with initially Linux-only advice, and unsupported hosts allocate normally.
Requested alignment remains guaranteed independently of page backing.
Eligible allocations own private mappings because global-allocator byte ownership
does not prove that page advice ends at deallocation. Exact unmapping closes
that lifetime without changing process-wide THP policy or promising speed.
Advice refusal keeps the same valid owner; acquisition failure retains the
constructor's existing failure policy.

## Observable buffer read-window capacity

Plan 87 exposes the existing descriptor's usable capacity through `b.capacity()`.
A caller can check a best-effort reservation before a bounded read without
inferring failure from the read's byte count. Reporting hidden allocator spare
would silently widen existing native read windows. The Pure scalar query instead
preserves descriptor authority, including growth by `read_line`, and changes no
allocation failure policy or owner lifetime. Capacity is not physical-memory
admission or a guarantee that future growth succeeds.

## Admitting line bodies before growth

Plan 102 checks the existing inclusive 64 MiB stripped-body limit before an
output append. Append-then-reject can double backing storage for a rejected
span even when the published read window stays unchanged. A possible trailing
CR needs only one scalar until LF, another byte or EOF classifies it; an exact-
cap CRLF line therefore does not depend on native refill segmentation. Existing
larger reservations remain valid; this is not a total heap or RSS ceiling.

## Mutating existing storage without hidden copies

Plans 65 and 66 complete the existing mutable-storage model. Typed `slice<u8>.set_*` stores
validate a whole scalar before writing; `fill`/`fill_S_E` and `copy_from` express bulk writes to an
already-published window. Their access rules remain the ordinary exclusive-backing proof, so an
overlapping copy is not silently given different semantics. Explicit `buffer.filled` construction
and `append_filled` growth remain distinct from overwriting existing bytes.

`array.truncate` retains the allocation and prefix while dropping only removed owned elements.
It avoids the allocation inherent in materializing a prefix, without adding a second array owner
or permitting an old longer view to survive suffix cleanup. General owning record-field
replacement uses the existing Drop plan after staging the RHS; it needs no string-only exception
and admits no new storage types. Disjoint field borrowing proves both place and backing separation:
the containing record is too coarse an alias identity, but two copied view headers are not evidence
of independent storage. These are the same ownership and borrowing rules at field precision.

## Why bounded random reads have a read-only File constructor

M12 A4 recorded `fs.open_ro` as a deferred escape hatch for a real non-mmap
random-read consumer. Request 21 supplies that consumer: model, transcript and
KV readers inspect bounded windows without changing their read-only inputs.
Sequential readers cannot express offsets and whole-file mmap reserves a large
address range. The same File with an O_RDONLY descriptor closes this gap without
a cursor, buffer policy or second handle family. Native descriptor-mode checks
make pwrite return Denied, including zero-byte writes; no compiler constructor
history or duplicated stored capability determines permission. Negative offsets
still abort first. Plan 84 owns the exact path, ownership and ABI contract.

Media AM-R03 needs regular-file admission and bounded positional access on one
descriptor. Checking through a reader and reopening a File leaves a pathname
replacement gap. `fs.open_ro_regular` reuses the established nonblocking
admission state machine and publishes the existing File; it adds no reader seek,
new owner family, duplicated permission flag or hidden content copy. Plan 185
owns the typed publisher and same-descriptor acceptance contract.

## Why synchronization is explicit on the existing owners

Request 31 separates draining a writer's existing buffer from asking the OS to
synchronize its descriptor. `sync()` reuses the same File/writer owners and
Result/Error model: writer flush failure wins before any native sync request.
Linux fsync and macOS F_FULLFSYNC express each platform's native completion
request without a silent weaker fallback. Drop remains cleanup rather than a
persistence promise. Parent-entry synchronization and crash-safe publication
require a separate protocol; ordinary readback cannot establish power-loss
survival. Plan 86 owns the exact conditional guarantee and error precedence.

## Why positional output has an exclusive constructor

An exists-then-create guard cannot protect a competing artifact: the ordinary
truncating constructor can destroy an entry created between those operations.
Request 30 supplies the same native final-entry exclusive acquisition already
used by sequential writers, returning the existing positional File instead.
One O_RDWR|O_CREAT|O_EXCL|O_CLOEXEC|O_NOFOLLOW open with mode 0644 subject to umask
makes the winner explicit without a second error, ownership or cleanup model.
Code(native EEXIST) protects occupied entries; partial outputs remain caller-owned
for explicit removal. Plan 85 adds no confinement, rollback or durability promise.

### Copy string sorting (Request 27, plan 88)

Direct sorting completes the existing Copy scalar `Ord` domain instead of
introducing a string-only ordering API. Characters and borrowed string headers
use the stable MIR sort already used by numbers and recorded keys. String
materialization owns only a result spine; keeping content-region and owner
generation facts avoids an implicit clone and prevents the fresh allocation
from laundering a local byte borrow. Keyed string elements use the same rule.
Move string elements require separate ownership work. Plan208 supplies explicit
comparators over the same Copy scalar elements. It reuses the sorter and ordinary
call transport, with two explicit operands before captures. Sequential Impure
comparators follow fixed insertion/merge calls; ordered-run shortcuts would add
or remove observable calls, so they are disabled. Comparator captures affect
call lifetime and effects, never the result element provenance.
Existing conservative bound-source generation loans for borrowed contents remain
the shared collector rule. Precision beyond those loans is separate work.

Plan220 extends that same comparator to already-formed independent Copy records,
using the complete graph classification shared with Copy producer/builder reads.
Copy alone is insufficient: a view or callable field can carry access authority.
Excluding those graphs allows complete AoS copies and ordinary two-record calls
without a new ownership or interprocedural permission model. No aggregate order
or key extraction is inferred. Plan221 admits the same independent records to
`sort_by_key`, retaining exactly-once key evaluation and the existing key owner
column. Both result-fact analyses exclude key-only captures while preserving
source/stage contents and call-time reservations. Direct sort still needs scalar Ord.

Plan 134 completes the previously deferred owned-string key path. Sorting keeps
comparison headers separate from an unsorted ownership column. The key call's
ordinary cleanup bit selects an owning header or null for that column, so its
single recursive Drop releases only keys carrying ownership.
Keys remain live for all comparisons without implicit byte copies or ownership
flags that must move through the sort algorithm. Source elements remain Copy.

### Direct bounded reads preserve caller-selected storage (Request 38)

`file.pread_into` exposes destination offset, requested length and file offset
without a transient copy or implicit buffer acquisition. A start at or before
initialized length permits contiguous extension; refusing holes prevents spare
bytes from becoming observable. Actual short counts preserve surrounding bytes
and only raise initialized length when necessary. Empty/EOF/error paths retain
that length; no-fill-loop behavior leaves chunking explicit. Published capacity,
not allocator spare, is the accepted range. Existing native-owner reservations
protect eagerly loaded File/Buffer inputs and end at the scalar call boundary.
Plan 89 owns the exact error, ownership, ABI and acceptance matrix.

## Explicit HTTP stream write budgets

A caller chooses a total budget for each complete output operation; partial writes,
EINTR and readiness wakeups do not extend it. Zero remains unbounded and performs
no deadline clock reads. The setter stores policy without I/O or allocation, uses
the existing Result/Error model and requires exclusive handle authority. A timeout
may follow a visible wire prefix, so send poisons while finish/reject consumes.

Linux uses per-call nonblocking send flags. macOS MSG_DONTWAIT did not bound a
full-buffer send in a native reproduction; first timed output therefore latches
checked O_NONBLOCK on the stream's sole owned fd. That fd is never published or
returned to the context/pool. A failed mode change is indeterminate and terminal;
Drop only closes. Configured-zero after latching uses indefinite readiness waits
without clocks. The default H1 blocking path remains for unlatched streams.
Plan 90 owns the complete source/native and platform closure.

## Bounded complete-request acquisition

A serial supervisor needs to return from accept when a peer never connects or
sends only part of a request. A finite readiness poll followed by blocking
accept/read does not provide that bound. One monotonic operation budget follows
selection, admission, parser input, malformed retries and pressure backoff;
selected descriptors are guarded before post-call expiration checks.

The sole-owned listener retains checked nonblocking mode once configured. Failed
F_SETFL can leave file flags and socket-effective mode inconsistent on macOS, so
Unknown recovery requires a successful mode reassertion even when flags already
show the requested bit. Fresh connections undergo checked blocking restoration
before publication to preserve existing response/Upgrade semantics. Zero after
latching uses indefinite readiness waits without deadline clocks. Timeout discards
partial input without consuming the listener; streaming uploads and event reactors
remain separate consumer requirements. Plan 90 owns the closure matrix.

### RAM observations remain OS facts

The nullary physical/available memory queries in [plan 101](impl/101-os-memory-observation-plan.md)
serve the resident-weight consumer without turning Align into a model/GPU manager.
The supported OS view and macOS estimate are explicit; cgroup admission, placement
and allocation success remain separate. Primitive Copy results need no new owner
or lifetime rule. Native queries use bounded scratch and no observation cache.

## RNG state in records

The existing Copy RNG stores four words and owns no external resource. Ordinary
record composition preserves that state without a clone, allocation or reseed.
Existing pointer-based `borrow mut rng` parameters advance a stored field using
the normal place/exclusion rules; no receiver copy-back convention is needed.
The semantic layout must match the existing LLVM `[4 x i64]` representation.
[Plan175](impl/175-rng-record-composition.md) owns the closure and specialized
placement exclusions.

### CLI finite values and explicit occurrence counts

Media's scale and adapter admission compose through the existing CLI builder.
`flag_f64` shares JSON's number grammar and binary64 conversion; parse rejects
nonfinite defaults and malformed/overflowing values before publishing a result.
`occurrences` preserves the distinction between absence and explicit empty values
without re-tokenizing argv. Last-value-wins stays uniform; callers own duplicate
and application-range policy. [Plan181](impl/181-cli-float-occurrences.md) records
the synchronous Copy observations and unchanged command/parsed ownership.

Subcommand dispatch already selects a contiguous argument range. Accepting its
`slice<str>` directly in the same parser avoids a caller-built header array;
the selected first element remains the command name. The existing synchronous
borrow and independently owned parsed text suffice without another argv source
or parser. [Plan206](impl/206-cli-argument-slices.md) records this carrier extension.


### Linear object keys

The tokenizer vocabulary in voice V001 makes repeated `key(i)` traversal
quadratic. `keys()` complements the existing `elems()` materialization with
one contiguous ordered `slice<str>`, preserving duplicates and index pairing.
Explicit arena storage keeps allocation and lifetime visible; clean keys borrow
input, while escaped bytes use the call's arena. A tape sibling walk skips each
nested value once. No iterator protocol, map type or owned value tree is needed.
[Plan186](impl/186-json-doc-keys.md) owns the native and compiler closure.

### Explicit normalization for tokenizers

Voice V004 provides a concrete normalization consumer: decomposed Japanese, Latin
and Hangul inputs change token IDs without NFC. `pkg.unicode` isolates Unicode
16.0.0 canonical normalization behind `nfc(str) -> Result<string, Error>` and a
static `version()` query. Fresh owned output and fallible scratch/output storage
preserve visible allocation and the one error model. Byte equality/order and
locale behavior are unchanged. Official complete NFC conformance, pinned data
and the existing sealed package/native bridge qualify this library capability;
no new language extension or ambient Unicode dependency is needed.
[Plan191](impl/191-unicode-nfc.md) owns its safety and compiler closure.


## Independent record task results

A worker may return several scalar observations as one ordinary Copy record.
The existing task slot and successful-wait proof already provide publication
and lifetime boundaries. Plan207 admits only a complete independent inline data
graph, reusing Plan182/205's authority rather than treating all Copy views as
independent. Reading the result copies bits and detaches the copied value from
the group; it neither transfers ownership nor invents shared mutable results.
Target layout and explicit alignment govern the same typed slot and trampoline.

### Complete DEFLATE framing

Zlib and raw DEFLATE complete the standard compression family using the same
libz engine and Align-owned memory wrapper. PNG clients should not each declare
an ABI-dependent uncompress2 binding. Their image parsing stays in the client;
framing validation, full-input consumption, bounded output and cleanup belong
to the shared codec. [Plan226](impl/226-deflate-framing.md) fixes the single-stream
contract without changing gzip/zstd concatenation. R156 adds the same optional
caller-selected output limit to all four decoders: a PNG header's expected extent
can bound staging before allocation, rather than reject only after decompression.
The default remains 1 GiB; this payload limit does not promise bounded native
workspace or RSS.
Dictionary selection belongs on the existing one-shot operations. Zlib identifies the
expected preset through Adler-32, while raw DEFLATE requires the caller to share
the bytes out of band. Zstandard accepts both raw contents and trained dictionaries.
[Plan265](impl/265-compression-dictionaries.md) records the validation and framing rules.

Using the existing I/O handles makes compressed files, pipes and buffered destinations work with
the same format rules as one-shot calls. Incremental publication allows large streams and leaves
flushing and recovery from partial output with the caller. [Plan266](impl/266-streaming-compression.md).

### Fallible raw carriers (Plan236)

Current private GPU metadata allocation needs recoverable refusal and partial
rollback. `raw.try_alloc` uses the one Result model and existing malloc/free
family; nullable failure would duplicate error handling, while an implicit owning
pointer would change raw's Copy/Static contract. Option, Result, sum, tuple and
ordinary-field transport therefore share one non-owning representation. Explicit
resource construction remains the way to acquire automatic cleanup. Collection
and foreign-carrier admission are independent capabilities, not consequences of
adding an internal Scalar leaf. K1 view authority is not supplied or consumed.

### Unfinished text-prefix observation

Plan210 gives `builder.bytes()` the existing read-only slice contract and the
builder's exact initialized prefix. Every write invalidates old views even when
it appends no bytes, so safety does not depend on spare capacity or allocator
behavior. Selected receiver storage identity remains distinct from contained
value roots; helper calls preserve that distinction. Explicit scalar/owned
copies and independent builders remain valid. Plan240 supplies ordinary-call
read-only authority; no permission bit, implicit clone or alternative accumulator
is introduced. Builder formation restrictions and typed-builder reads remain
separate contracts.

## External writable windows

An unsafe producer may retain an initialized external range under an existing mutable resource borrow. This avoids an extra owned Buffer copy without introducing permission types or writable ordinary returns. Scalar writes preserve the lifetime but retire overlapping UTF-8 validation. The synchronous File writer consumes that same authority; transfer completion and GPU ownership remain wrapper obligations. Plan244 owns the exact source and native contract.

### Dense bit storage

A borrowed byte pointer, bit offset and logical length let a four-word expert mask and a partially filled final byte share the same indexing contract. Writing one bit preserves the rest of its byte; the borrow checker therefore treats that byte as shared physical storage. An empty window retains its parent lifetime without advancing the pointer. The independent bandwidth decision for SoA boolean columns stays with that layout's producers. [Plan271](impl/271-borrowed-bitsets.md)

## Shared memory across local processes

A foreign writer could invalidate a borrowed UTF-8 view or mutate a value
under a Pure operation. [Plan 280](impl/280-shared-memory.md) pins
the fixed-size System V attachment against truncation and serializes all
payload access by cooperating peers. [Scoped windows](impl/283-shared-memory-windows.md)
extend this same exclusion through a synchronous action. Ordinary Align
parameter modes and scalar-only results bound the loan to the call.
An edit publishes even after an early return. Rollback would require a
second payload or an undo log. Explicit copies remain useful when a
snapshot must survive release or a slow operation would block peers.
