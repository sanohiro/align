# Multiplexed HTTP/2 response streams

[Plan 279](279-http2-client.md) owns single-response h2, TLS negotiation,
request grammar, field validation, protocol checks and wire limits. This
extension exposes a second delivery mode on the same client engine.
It leaves existing methods unchanged. No server, pool, retries, redirects,
HTTP/1 fallback, h2c, push, upload producer, implicit parallelism or worker.

## Public contract ledger

| Surface | Contract |
|---|---|
| `http2_streams` | New globally named, arity-zero nominal opaque Move owner, composition as for `http_request` in [the ownership ledger](std-design/http-client-composition.md). An independent connection, request state and response heads live until close or Drop. Heads already published remain through Drop. Moving only transfers the pointer. No client loan, implicit copies, reflection, extern or task capture. All methods below are impure and require a bound local receiver. Opening and observation allow shared borrow. Submission and advancement require ownership or borrow mut. Evaluate receiver first, protect it through argument evaluation and consume each request exactly once on entering its call, including errors. Earlier exits perform no call-site move. |
| `cl.request_stream_http2(req: http_request) -> Result<http2_streams, Error>` | Validate as for Plan 279, snapshot client policy, response limit and default timeout, allocate a session and queue stream 1. Establish one fresh verified ALPN h2 TLS connection before returning. No request bytes until advancement. The first request's effective timeout governs the shared connection throughout. Neither client nor request backing is borrowed after return. The owned request body transfers without copying. |
| `s.submit(req: http_request) -> Result<i64, Error>` | Queue before the first valid advancement. Return the assigned positive odd stream ID, starting with 3. Admit up to 32 total requests, subject to peer scheduling. Reject a closed submission phase or full set as Invalid before examining the request. Apply Plan 279 request field and body limit validation, then require identical normalized HTTPS origin (Plan 269 DNS/IP and port, Denied on mismatch) and matching effective timeout (Invalid). Clients with offline CRLs deny additional submissions after these checks (Denied) to preserve mandatory fresh verification per request. No network I/O. Validation failure preserves the existing set. Engine failure invalidates the entire session with the returned error. |
| `s.next(out: mut buffer) -> Result<i64, Error>` | Clear the positive-capacity bound mutable buffer, invalidating earlier views as for `http_read_stream.read`. Zero capacity is Invalid without advancing. Return one positive stream ID per event in receive order. For each ID issue one final-head event (empty buffer), zero or more nonempty DATA pieces at most buffer capacity, then a distinct completion event (empty, `ended()` true). Even a HEADERS-only response has both empty events. Zero is stable completion of all streams with an empty buffer. No ordering across IDs beyond the engine's callback order. Final status 4xx or 5xx is ordinary data. |
| `s.status() -> i64`, `s.header(name: str) -> Option<str>`, `s.ended() -> bool` | Observe the last positive event. Return zero, None and false before the first event or after zero or a next error. A failed submit leaves this selection unchanged. Header lookup uses the first final field matching ASCII-case-insensitively. Borrow UTF-8 input only during the call, embedded NUL or invalid name finds nothing. The returned UTF-8 view borrows immutable storage of this owner until Drop and survives direct advancement to other heads. A call lending the entire owner via `borrow mut` keeps the ordinary exclusive-call rules. No getter allocation. |
| Validation and failure | Reject null ABI output slots, then clear writable outputs before handle validation. Null inputs are Invalid (empty sentinel for observers). Null-safe Drop. Plan 279 UTF-8, NUL, grammar, length, authority and limit validation precede use. Each response has its own smaller positive client/request cap, default 1 GiB. Declared or delivered excess yields Code(-1) with explicit cap, Invalid otherwise. Wire ceiling is the checked sum of per-stream body allowances plus 8 MiB per stream. Protocol error, incomplete reset or GOAWAY excluding any submitted stream before overall completion is Invalid. Preserve an already valid end on later reset. Enforce push-off, shared HPACK and independent stream state. Stop at the first connection or stream error, close once, retain published heads and repeat the terminal error without further I/O. Already observed bytes can be partial. Pending events from the failing input may be discarded. Treat bodies as complete only after their end event and check for overall completion. |
| Transport and space | Reuse Plan 279 TLS policy, signal protection and per-I/O timeout (zero blocks). Track outstanding connection stalls across calls, excluding time in the caller. Peer activity may keep an individual stream waiting. Poll both directions and preserve independent write-stall deadlines while reading. Never queue another TLS input while events remain. Keep a single 16 KiB plaintext window and checked DATA offsets into that window, one 32 KiB ciphertext scratch plus the existing bounded write BIO. Event storage grows only with callbacks in one window, with at most two non-DATA events per admitted stream. Reuse it across reads. No payload accumulator, second body staging buffer, allocation per chunk or hidden drain on Drop. nghttp2 copies headers, controls HPACK, scheduling and flow control. Moved upload bytes live until sent or teardown. Release network state promptly on terminal success/error or abandonment. No latency guarantee. |
| Identity and documents | New nominal canonical leaves (type 89, scalar 69) share the existing interface format. Use compiler-owned discriminators and typed MIR. Source, compiler and static runtime identity invalidate previous builds. No new C dependency or wire format. Keep Plans 19 and 20, draft, digest, design notes, Settled, HTTP and client-composition design, guide 18, English and Japanese mirrors and runnable example aligned. |

## Implementation closure matrix

| Invariant | Owner and acceptance |
|---|---|
| Type, effects and formation | Sema local/exclusive receiver and mutable buffer checks. Request source consumption and receiver protection through argument exits. Preserve header storage and reject overlapping move, replacement or Drop while live. Existing Move traversal for results, returns, joins, loops, `?`, `else`, pattern matching, `map_err`, generic replay and aggregate cleanup. Driver `http2_client` adds both checking modes, imported helpers, bad operands, view and moved-source controls. Reuse `http_client_composition` for inherited carrier behavior. |
| Checked HIR and MIR | Extend request operations for open and submit with exact local receiver, moved request, result and exclusive submission validation. Extend stream observations and advancement with typed owner discrimination, verified writable buffer and exact output. Reject forged envelopes before lowering. Preserve guarded request source nulling after evaluation, termination fences, initialized native outputs, one success-path ownership transfer and one free. MIR validation and producer owners, canonical graph golden round trips and malformed tags, both whole and per-unit driver LLVM calls and runtime ABI audit. |
| Native | Seven HostState keys with `align_rt_http2_` prefix. `open`, `submit`, `next` A24 status(ptr receiver, ptr request or buffer, ptr out) with handle, i64, i64 outputs. `status` A29 i64(ptr), `ended` A03 i32(ptr), `header` A22 i32(ptr,ptr,i64,ptr), `free` A62 void(ptr). Lend the session-owned callback state only across synchronous send/receive. Clear the pointer on return. No callbacks beyond synchronous nghttp2 calls, no active borrow across such a call. Delete engine before state. Never retain callback pointers, check offsets against the actual input and consume queued ranges before reuse. Only one exclusive session mutation at a time. Arm SIGPIPE protection per network action. Preserve the encrypted output cursor between advances. Do not bypass it on shutdown. |
| Regression owners | Runtime `http2_tests` covers verified TLS peers requiring concurrent request headers, interleaved streams, multiple windows, tiny caller buffers, header lifetime, early final response and reset, terminal errors, mixed origins, mandatory CRL freshness, caps, timeout, late submission, null slots and Drop. Exercise flow control beyond 65,535 bytes, session isolation and bounded staging independent of total payload. Existing Plan 279 duplex and wire-boundary owners stay active. Build and run the example against a local h2 peer. |
| Capability boundary | One implementation may exceed 1,000 handwritten lines. Type, native ownership, callback routing, compiler validation and TLS fixtures must land together. A second protocol engine or dormant type would duplicate lifetime and framing proofs and leave no usable streaming consumer. |

## Reviewed boundaries

- The nghttp2 outbound queue count includes pending request HEADERS.
  Subtract unsent requests, tracking admission in the pre-send callback.
  Only drain control traffic ahead of blocked writes. A serialized header
  block may span multiple frames, so admit one block at a time. Exercise
  multiple large valid request heads beyond the 512 KiB write BIO bound.
  Keep Plan 279's backpressure and queued-error control.
- Invalid output or zero capacity precedes any terminal state. Clear the
  selection on a failing next. Invalid submission never changes it, even
  after completion. The existing network failure repeats on valid advances.
  Reject SIGPIPE setup failure before network work. Close an abandoned or
  failed connection directly without sending shutdown bytes. Restore the
  socket write BIO only for fully successful transport with no pending bytes.
- Before exposing any header, transfer its final byte storage and spans
  into retained head storage outside the callback state. Never mutate its
  bytes or invalidate the allocation during advancement or terminal failure.
  Test a retained header past another stream and past terminal failure.
- Pause the per-direction monotonic budgets before handing events to the
  caller. Resume the unspent portions when entering the network loop again.
  This keeps repeated data events from indefinitely renewing a blocked
  socket write. Test with synthetic instants at the exhaustion boundary.
- Keep the existing connection wire ceiling. For multiplexed inputs each
  submitted ID, including a completed ID, has an additional ceiling of its
  selected cap plus 8 MiB until overall completion. Count the full frame at
  admission including padding, continuations and unknown extension types.
  nghttp2 deliberately omits some ignored types from its begin-frame callback.
  A single cursor per connection carries only a split nine-byte frame header,
  used length and bytes to skip. Read the 24-bit payload length and 31-bit
  stream ID in network order, masking the reserved high bit. Do no protocol
  interpretation. Zero and unknown IDs charge the connection alone and the
  engine decides their validity. Clamp input to the connection ceiling first.
  On per-ID excess give the engine the preceding prefix up to but excluding
  the failing header's final byte. An already validated completion of the
  whole set wins, then a prior engine error, otherwise Invalid. Cover split
  and coalesced input, exact fit, one byte short, asymmetric limits, unknown
  types and IDs, completed IDs, padding, continuation and terminal precedence.

The common MIR operand traversal also checks the physical form of each
borrowed argument. A raw Borrow or BorrowMut argument is the address of the
caller's slot. Lowering binds it only by storing the argument in its own
parameter slot at entry. Reading the value requires a load or a typed place.
Check every statement and terminator, including nested inputs, because a
well-typed alias can otherwise pass the same address to a native operation.
ByValue and Out use the existing value ABI. Cleanup operands and borrowed
places keep their existing checks. The whole-program and partition controls
in `http_mir_gate_preserves_owner_identity_and_authority` replace every
borrowed HTTP/2 operand directly and through an SSA alias. Borrow, replacement,
projection and Out driver suites cover legal uses.

The [XML producer proof](std-design/xml.md) authenticates the access of
selected values. XML next and getter calls receive the reader handle, while
the shared or exclusive ABI parameter holds its address. The XML owners
retain direct ByValue inputs and exercise borrowed readers and a shared
condition through typed loads. A negative case passes the borrowed address.
The SoA decoder owner copies the loaded shared header, with a separate
rejection for binding that address to the decoder's output slot. LLVM skips
borrow bindings, so an address store alone could never perform this copy.
Checked HIR validates both the receiver and its local through the existing
shared or exclusive handle predicate.

An advance resets both the initialized storage length and the public buffer
length together. The interleaved TLS owner checks them after every event and
reuses the storage with `pread_into` immediately after the end and after
exhaustion. The failure owner checks nonempty windows on repeated errors.
A missing output ID clears the observer selection without consuming an event.
The interleaved owner exercises that rejection on a head and an end while
keeping the published header loan live.

## Local measurement

On an Apple M1 running macOS 27.2.1, build
[`http2_streams.align`](../../examples/http2_streams.align) with
`alignc build`. Run with two same-origin URLs against a local TLS peer that
waits for both requests, interleaves up to 16 KiB per DATA frame and respects
connection and stream window updates. Use the example's single 8 KiB buffer.
The median client peak resident size from three alternating `/usr/bin/time -l`
runs was 7,389,184 bytes for two 256 KiB bodies and 7,356,416 bytes
for two 32 MiB bodies. The peer ran in a separate process. These local
measurements impose no platform-independent bound. A separate Node HTTP/2
peer observed concurrent streams 1 and 3 on one connection and returned
135,000 bytes with status 200 and 96,000 bytes with status 404.
