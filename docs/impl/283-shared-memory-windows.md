# 283 — Scoped operations on named shared memory

## Public contract ledger

This extends [Plan 280](280-shared-memory.md) on its three targets. No new
language feature, public type, standalone borrowed view, default argument,
wire format, configuration or mode. Both calls are impure. Each expression
is evaluated exactly once, receiver first, then arguments left to right.
The receiver is a bound live local attachment as in Plan 280.

| Source | Inputs, effects and result |
|---|---|
| `r.inspect(offset: i64, count: i64, action: fn(slice<u8>, i64) -> i64) -> Result<i64, Error>` | Shared borrow. Under whole-region exclusion call action once with a read-only byte window and the current generation. Return its scalar, including negative values. Preserve the generation. |
| `r.edit(offset: i64, count: i64, expected: i64, action: fn(borrow mut slice<u8>) -> ()) -> Result<i64, Error>` | Owner or borrow mut. With the expected generation locked, call action once with a temporary mutable descriptor for the selected, initialized byte window. On normal return publish the writes and return the next generation. A no-op, descriptor reassignment or early callback return also publishes. No conditional abort or rollback. |

The callback uses ordinary Align function values, parameter modes and
Copy-only capture rules. No effect restriction. A named function supplies
the mutable parameter. No return of a window, hidden lifetime extension,
new worker permission, mode conversion or unsafe escape. Callback-local
borrows end before release. User code can allocate or copy explicitly.
Neither operation allocates a heap object nor copies payload bytes to a
temporary. The zero-copy promise covers preparation, invocation and
publication, not arbitrary code in the action. It does not imply any
particular vector width, physical page size or execution time.

Use Plan 280 native range and publication rules. Reject negative count,
negative offset, offset past the end, count beyond the remaining length,
then negative edit expectation as Invalid before acquiring. Zero length at
end is valid and still calls the action. The window is binary, including
NUL. No decoding. Busy gives Code(EBUSY), stale edit Code(EAGAIN), matching
edit at i64::MAX Code(EOVERFLOW), lost acquisition race Code(EBUSY).
No retry. A failure never invokes the action, changes bytes or advances
generation. Observation at i64::MAX remains legal. One strong AcqRel
claim spans every byte access. The attachment pins the mapping despite
unlink. A Release store ends the claim exactly once on every normal
callback return. Even a second attachment cannot observe the generation
or access any window during a claim. Its failure cannot release the first
claim. Length, open and unlink retain Plan 280 semantics. A nested action
on a different region is independent.

Only cooperating processes participating in Plan 280 may access this
memory. The original private identity, layout and single atomic state word
are unchanged. Open reads only the header. Copy transfers retain their
atomic byte operations. During a successful claim ordinary byte accesses
by the callback are permitted because no other payload access can
overlap. A byte transfer uses short-lived atomic references. No Rust
reference to payload bytes spans a window grant. Never assume the first
byte is over-aligned. Native code must
preserve the protocol, use a window only during this callback, and may
not retain a pointer, change the mapping or unwind across the call.
A malicious peer with the same user's permissions can violate the protocol.
Abrupt termination, including a trap or process exit, can strand the claim
with partial writes. Recover by unlink and recreation, never lock theft.

## Compiler and ABI

The checked ProcessLive operation owns this complete synchronous call.
No separately expressible acquire, pointer or release in HIR or MIR.
Check callable types including modes, live provenance, no cleanup bit and
exact result at the source, HIR replay and MIR producer gates. The backend
calls the native begin once with private stack storage, branches on zero
status, calls the ordinary closure ABI (including its environment) only on
success, invokes the matching release and transports the scalar through the
existing status/result path. Guarded failure must never read a window.

| Runtime key and symbol | ABI | Escape indices |
|---|---|---|
| ShmInspect / align_rt_shm_inspect | A07 i32(ptr region, i64 offset, i64 count, ptr out) | 0,3 |
| ShmEdit / align_rt_shm_edit | A06 i32(ptr region, i64 offset, i64 count, i64 expected, ptr out) | 0,4 |
| ShmFinish / align_rt_shm_finish | A66 void(ptr region, i64 generation) | 0 |

Effects HostState, ArgMem Unstated, Release None, no parameters with
attributes, no fresh return or divergence. Begin validates region and
out addresses, alignment, overflow and disjointness before any store.
Reject a null, misaligned or overflowing region or output address or their
overlap as Invalid without storing. Only after those checks, initialize
output before checking range, expectation or state.
Valid private output is a C pair at offsets 0 and 8 (16 bytes aligned to
8), data pointer and generation to release. Null and zero on service error.
The release generation is current for inspect and current + 1 for edit.
Form an independent slice descriptor (data, original count), passed by
value to inspect and by writable stack address to edit. This descriptor
cannot change the private generation or affect the release address. Even
empty windows carry the checked start address.
The caller must pass a live shell, valid output disjoint from mappings and,
on success only, release that same live attachment with exactly that generation.
There is no recoverable work between grant and delivery. No callback before
grant or release after failure. No callback pointer enters Rust.
No change to nominal IDs, interface encoding, module artifacts or cache
options. Rebuild with compiler and runtime fingerprints.

## Implementation closure

| Invariant | Implementation and owner |
|---|---|
| Formation and lifetime | `process_live` schema, source checker, HIR and MIR validation. Driver `shm::formation_and_loans` and `shm::malformed_records` cover signature/arity, mode and result mismatch, borrow violation, rejection of returned carriers and read-only mutation through derived views, joined task and typed read where legal, early exit, invalid substitutions and retired receiver, whole and partition. No borrowed result or transfer of callback ownership. |
| Move, replacement, cleanup and joins | No new owner. Reuse the Plan 280 handle, capture and linearity checks, source nulling, construction, replacement, return and Drop. Driver `shm::cross_process_publication` covers imported helpers, generic transport, if/match/else/?/map_err, loop joins, early exit, ordinary and warm units and ThinLTO. Extend it with scoped read/write, generation, callback return, no-op and denied edit. |
| Native lifetime, status and exclusion | Runtime `shm::tests::windows` plus `publication_and_crash` cover pointer equality into the pinned mapping, null/misalignment/overlap, invalid ranges, stale generation, exhaustion, empty, peer exclusion through independent mappings, reentry, release after an empty window, unlink/recreate, release and death under the same state protocol. |
| Artifact and resource | Runtime key inventory, declaration golden, ABI rows and export audit. Compare a real Align in-place reduction/update with explicit transfers, equal bytes, checksum and generation. Inspect raw IR for direct argument flow, one release, no payload staging or allocation. Record local measurement without a timing threshold. |
| Sources | Update draft, digest, design notes, Settled, roadmap, ledgers 19/20, Plan 280 scope, std.shm and guide (English then Japanese) and a checked example. |

One capability covers read and edit because the lock, callback path,
lifetime proof, failure exclusion and publication protocol must agree.
A split would duplicate those proofs and expose a dormant native pointer
facility. Keep the owners together even if the hand-written diff exceeds
1,000 lines.

## Local measurement

An Apple M1 running concurrent builds compiled an Align program with LLVM
22, `--profile release --target-cpu baseline`. Each run created a fresh
1 MiB region. Each of 64 rounds incremented every byte once, then summed
every byte and the observed generation. The copy variant used
`read_into`, the increment loop, `write`, a fresh `read_into` and the sum
loop. The direct variant used `edit` and `inspect` with those same loops.
The copy variant allocated its reusable 1 MiB scratch array before timing.
Both measured just the rounds via `time.instant()`. Each run finished at
generation 64 with total 2,181,040,160.

After one warm pair, ten alternating-order pairs gave medians of 147.55 ms
with copies and 9.37 ms with windows. The latter removed 192 MiB of
explicit transfers per run and the scratch array. The optimized direct
increment loop used 16-byte vector loads, adds and stores with byte
alignment. Timing includes the difference between atomic byte transfers
and direct vectorized work. It depends on the host and workload and has
no acceptance threshold.
