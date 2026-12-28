# 280 — Named shared memory for local processes

[Plan 283](283-shared-memory-windows.md) extends this baseline with
callback-scoped views while holding the same region claim. These copy
operations and the private layout are unchanged.

## Public contract

`import std.shm` names one opaque Move type, `shm.region`. On Linux x86-64 /
arm64 and macOS arm64 it attaches a fixed-size System V shared memory segment.
All calls evaluate arguments once, left to right, with no optional arguments.
Each read or write copies one explicitly bounded byte window. These methods
provide no shared view, raw pointer, implicit retry, wait, resize, implicit unlink or new error type.

| Surface | Contract |
|---|---|
| `shm.create(name: str, size: i64) -> Result<shm.region, Error>` | Impure. Validate name, then size. Exclusive creation, 1 through 1,073,741,736 payload bytes (1 GiB including header). Kernel limits still apply. Stock local macOS allows 4,194,304 bytes per segment, hence 4,194,216 payload bytes, subject to system-wide limits. Generation zero, zero-filled payload. An occupied key returns Code(EEXIST) without opening or modifying the existing object. |
| `shm.open(name: str) -> Result<shm.region, Error>` | Impure. Open an existing region by name and validate its exact identity. Never create or initialize. A busy region can still be opened for cleanup. |
| `r.len() -> i64` | Pure. Read the immutable payload length cached in this private handle. |
| `r.generation() -> Result<i64, Error>` | Impure. Return the current published generation with one acquire load. A competing operation can advance it immediately. |
| `r.read_into(offset: i64, out destination: slice<u8>) -> Result<i64, Error>` | Impure. Use the ordinary process byte-output admission (writable array or proved writable slice, including forwarded out). Copy exactly the destination length and return the matching generation. On error leave all destination bytes unchanged. Ordinary byte-write invalidation applies, including on failure. |
| `r.write(offset: i64, expected: i64, data: bytes) -> Result<i64, Error>` | Impure. Use the ordinary byte-view checker for str, string or slice<u8>. Binary zero is data. Publish exactly this window at generation expected + 1 only if expected still matches. Return that new generation. No writes on error. Even an empty successful publication advances the generation. |
| `r.unlink() -> Result<(), Error>` | Impure. Remove the name of this attached incarnation via its pinned segment ID. Existing attachments remain usable until detached. A later create starts an independent region. A stale handle cannot unlink the replacement. Repeat or concurrent unlink may succeed or report a native error once the old name is gone. |

Methods require bound local receivers. Len, generation and read_into permit
shared helper parameters. Write and unlink require an owner or borrow mut.
Ordinary owner replacement releases the previous attachment. No retained
arguments, arena roots, captures, foreign layouts or direct handle collections.
Use the fs.sealed_file rules for parameters, returns, natural records, sums,
Option and Result. Owned matches may transfer a payload. Borrowed sum payload
projection, task inputs/results and scalar collections containing a handle
at any depth reject. Ordinary AoS arrays of owning records keep recursive Drop.
OutBytes accepts writable fixed or dynamic arrays, their writable subslices,
aliases proved to retain those writable roots and forwarded out slice roots.
A borrow mut slice, unproven alias, read-only input or validated text alone
gives no such proof. Drop detaches one mapping and releases its
private heap shell. A null moved slot is inert. Every successful create or open
allocates one fixed shell. Methods allocate no payload staging or new shell.

## Name, identity and crash boundary

Validate UTF-8 bytes as 1–63 ASCII letters, digits, underscore, hyphen or dot.
NUL, empty, non-ASCII and slash reject as Invalid before any syscall. Resolve
a nonprivate key using FNV-1a 32, starting at 2166136261. For each byte of
`ALSHM001`, effective UID (u32 little-endian), then name without terminator,
xor the byte into the hash and multiply by 16777619 modulo 2^32. The key is
1 + hash modulo 2147483647 (modulo before addition). Identity includes the complete name, effective UID and OS IPC namespace.
Hash collisions can deny creation. They cannot alias another name. This is a
cooperating same-user protocol. A malicious process with that user's write
authority can impersonate a peer or corrupt its bytes. The IPC namespace
must remain fixed. Native callers must never switch namespace under handles,
replace mappings or impersonate this process's SysV creator operations.

Create uses IPC_CREAT | IPC_EXCL | 0600. On open check IPC_STAT for creator
and current owner both equal to the effective UID, low permission bits 0600
(otherwise Denied) and total size 89 through 1,073,741,824 (otherwise Invalid).
Attach by ID, repeat IPC_STAT on that pinned attachment before dereference, and
require the key still resolves to this ID. Validate the header, including exact
payload length against that kernel size. Before assuming any Rust memory
access discipline on foreign storage, copy the header into a private stack
buffer via a kernel read of this process (Linux process_vm_readv, Darwin
mach_vm_read_overwrite). Fail closed on unavailable or short copies. Require
an exact magic, size, name and padding match. Only an object advertising that
complete protocol is assumed to obey it. Recheck magic with Acquire. Any
concurrent initialization may cause a transient Invalid result.

On create validate pinned creator PID (this live process), key, size, UID
and permissions. Claim an uninitialized header by an atomic compare_exchange
of zero magic to a private initialization marker. Only the successful claimant
may initialize. Publish magic last then expose the handle. No raw shared field
controls a pointer, offset or cached size. No fallible work remains after
the claim. Any earlier failure, including initial shmat failure, leaves the
name for administrative cleanup unless already removed. An unpinned ID or
unverified foreign segment never authorizes a write or IPC_RMID. Every failed
attached path detaches. No open failure removes anything. A successful
unlink can race open after the final identity check. The returned handle then
continues to denote the original attachment.

System V segments have no descriptor that a peer can truncate. Removing a
name keeps the storage alive for existing attachments, avoiding the file
truncation SIGBUS path. No signal handling or SHM_NORESERVE. Host resource
exhaustion and abrupt death can still terminate a process. The kernel detaches
its mappings. Names normally persist, unless the host removes them at
last detach (e.g. Linux kernel.shm_rmid_forced) or destroys the namespace. After interrupted initialization before magic
publication, open rejects the incomplete identity. An administrator must
inspect and retire that orphan outside the library. After a process dies in
a transaction, accesses fail busy. Open and unlink remain available. Never
automatically steal a lock from a slow peer.

## Private native layout and synchronization

All target machines are little-endian 64-bit with native aligned lock-free
64-bit atomics. Segment offset 0 holds an atomic u64, zero before claim, 1 during initialization and then the bytes
`ALSHM001`, published with Release and checked with Acquire. Offset 8 holds
an atomic u64. Bit 63 is busy, the remaining bits are generation. Offset 16
holds the payload length in eight little-endian bytes, offset 24 the name
length in one byte, 25–87 the name padded with zeroes, and 88 the first
payload byte. The independently computed UID 501, name
`demo-1`, size 4096 vector gives key 1347879775 and initial header hex
`414c53484d303031000000000000000000100000000000000664656d6f2d31`
followed by 57 zero bytes. Validate the entire header identity on open.
Cooperating processes use aligned native lock-free atomics on coherent
shared pages on x86-64 and arm64. Header initialization and copying transfers use
atomic bytes. Scoped operations under Plan 283 can use ordinary payload
accesses under the same lock. The two atomic words are accessed at full
width only. No Rust slice or ordinary reference into concurrently mutable
payload storage. This process-local protocol has no serialized compiler
artifact or user-managed interchange format.

Validate native arguments and offset before the range (`offset <= len`,
`count <= len - offset`), then nonnegative expected generation. Empty at end
is valid. A single Acquire load observes state. Busy returns Code(EBUSY).
A different expected generation returns Code(EAGAIN). At i64::MAX a matching
write returns Code(EOVERFLOW). Attempt one strong AcqRel compare_exchange
from the observed generation to busy with that same generation. A lost race
returns Code(EBUSY). Under this exclusion there are no fallible operations.
Load or store relaxed payload bytes and Release-store the published generation,
unchanged on read. Generation needs only the initial load. Neither a busy nor
a stale error exposes a partial window. Explicit unlink never takes this lock.
Other native failures use the normal errno mapping. An absent name maps to
NotFound. Invalid ranges, malformed headers and invalid names map to Invalid.

## Compiler and ABI

Reuse the process IPC operation schema (`ProcessLiveKind`) including Text,
Integer, Owner, Bytes and OutBytes. Source, checked HIR, complete MIR producer
and LLVM consume one exact operation/arity/result table. Preserve the receiver
place through every later eager operand and retire it at the action. An early
exit issues no later operation. The public type is nominal `shm.region` only,
required import std.shm, Ty tag 88, Scalar tag 68. Existing one-pointer handle
slots, recursive Move, source nulling, Drop and interface rules apply.
Constructors produce one typed Result in MIR, without an addressable output
slot. LLVM owns the private scratch, loads it only on a zero native status,
and translates the other statuses using the normal Error table. The producer
requires exact Error identity, a unique definition and a matching discriminant
guard before extraction. A guard proves the arm only. Each successful attachment
can transfer once per path. Whole-result moves, extraction, owner replacement
and destruction retire earlier aliases. Native inputs carry values after
dereferencing borrow slots. A forwarded output retains its out representation.
No new interface field, CLI option or cache format. Compiler and runtime
fingerprints invalidate artifacts. Compare whole, per-unit, warm and ThinLTO.

| Key and symbol | Native ABI | Escape indices |
|---|---|---|
| ShmCreate / align_rt_shm_create | A07 i32(ptr name, i64 n, i64 size, ptr out) | 0,3 |
| ShmOpen / align_rt_shm_open | A08 i32(ptr name, i64 n, ptr out) | 0,2 |
| ShmLen / align_rt_shm_len | A29 i64(ptr region) | 0 |
| ShmGeneration / align_rt_shm_generation | A19 i32(ptr region, ptr out) | 0,1 |
| ShmReadInto / align_rt_shm_read_into | A12 i32(ptr region, i64 offset, ptr bytes, i64 n, ptr out) | 0,2,4 |
| ShmWrite / align_rt_shm_write | CompressDictionary i32(ptr region, i64 offset, i64 expected, ptr bytes, i64 n, ptr out) | 0,3,5 |
| ShmUnlink / align_rt_shm_unlink | A03 i32(ptr region) | 0 |
| ShmFree / align_rt_shm_free | A62 void(ptr region) | 0 |

HostState, ArgMem Unstated, no parameter attributes, no fresh return,
nondiverging, Release None except Free HandleOnly. Native i32 zero is success,
otherwise the fixed status table. Outputs are pointer-sized handles or i64.
Require a valid aligned output disjoint from all inputs before zeroing it.
Reject null, negative or overflowing spans, null with nonzero length,
misaligned handles and overlapping shell/byte/output ranges before forming
any reference. Zero-length data may be null. Invalid native locations, spans or
overlap return Invalid without storing. Service errors leave valid output zero.
Non-null shell lifetime, valid memory, initialization, exclusive writable
destinations and disjointness throughout each successful transfer are unsafe
caller obligations. A different locked region may back a Plan 283 input view.
An attempt on the same region fails as busy before any payload access.
These copy methods return no shared pointer to Align. No error channel on len or Drop.

## Implementation closure and acceptance

Reopened after the first producer review. The following rows close the
constructor and receiver proofs independently of source checking. Each MIR
mutation must fail whole-program and partition publication while the unmodified
program must pass both.

| Boundary | Invariant and owner |
|---|---|
| Constructor and guard | The producer checks definition dominance through native inputs, aliases and the discriminant. A borrowed path cannot select a region through an unchecked carrier. `shm::malformed_records` reorders the test and constructor and projects a stored result without a guard. |
| Transfer | Track the lifetime of an attached owner through SSA aliases and saved slots. A payload extraction, whole-result consumption or cleanup precludes any second transfer on the same path. Joins conservatively combine retirement, including backedges. A fresh construction or assignment establishes a new owner. `shm::malformed_records` duplicates extraction, moves the carrier and retires its slot. `shm::cross_process_publication` retains the legal branch, loop, early-exit and generic paths below. |
| Native receiver and eager operands | Accept the loaded local handle while its owner is live. Reject a raw borrowed address, including through aliases. Intervening Drop, overwrite or ownership transfer invalidates the receiver. `shm::malformed_records` mutates each case and preserves legitimate forwarded out buffers. |
| Final key recheck | `shm::tests::attachment_lifecycle` distinguishes a failed lookup (native status) from successful lookup of a replacement (Invalid). Perform exact attachment-count assertions in an isolated subprocess. |
| Fixture lifetime | `shm::cross_process_publication` keeps the cleanup attachment pinned by the surviving fixture parent until the bounded child group is retired. Check early exit and ensure cleanup never follows the name to a replacement. |

| Axis | Owner |
|---|---|
| Formation, modes, borrow expiry, eager move/replacement, captures and invalid input | `shm::formation_and_loans` in the driver, checked HIR/MIR mutations in `shm::malformed_records` and builtin import tripwires. Include owning AoS records, borrowed payload and task rejection, nested forbidden collections, readonly and forged out buffers, forwarded out and writable subslices, UTF-8/codec invalidation after success, error and empty reads, and unrelated buffer controls. Remove, reverse, bypass or substitute the status guard in whole and partitioned MIR. |
| Construction, return, whole-owner replacement, generic/carrier move, nulling, Drop, branch/match/else/?/map_err, loop join and early exit | `shm::cross_process_publication` with imported helpers, two real processes, whole/unit/warm/ThinLTO, and native attachment counts in `shm::tests::attachment_lifecycle` |
| ABI forms/effects and cache | Nominal tag goldens both directions, ordered key inventory, declaration golden, runtime native export audit and ledger rows 19/20 |
| Authority, malformed headers, cleanup and failure | `shm::tests::attachment_lifecycle` covers duplicate, missing, active foreign storage, failed attach and recycled creator ID, independent key/header vector, same-key wrong-name rejection and reuse, old-ID unlink, post-attachment rejection and Drop. `shm::tests::window_and_native_errors` covers nil, overlap, bounds, stale, generation overflow, output and unchanged-data guarantees. |
| Synchronization | `shm::tests::publication_and_crash` covers competing writers, busy reads, real child death before magic, under read/write exclusion and after publication, new-name recovery and complete snapshots. A parent attachment owns bounded cleanup on every path. Driver process fixture uses exclusive scratch and bounded child lifetime. |
| Documentation | draft, language digest, design notes, Settled, roadmap, std design and guide (English and Japanese), runnable example. No throughput promise. |

The type, validated operations, one native owner and real process consumer
belong in one change. Mechanical handle and ABI sweeps plus failure owners can
exceed 1,000 lines. Splitting them would ship inaccessible or unchecked
operations and require duplicate ownership and artifact proofs.
