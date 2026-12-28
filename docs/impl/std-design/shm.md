# std.shm — named shared memory

> 🌐 **English** · [Japanese](./ja/shm.md)

Import `std.shm` to exchange bytes between cooperating processes with the
same effective user and IPC namespace. Supported targets are Linux x86-64
and arm64 and macOS arm64. See the [working example](../../../examples/shared_memory.align),
[implementation contract](../280-shared-memory.md) and [scoped windows](../283-shared-memory-windows.md).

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

## Ownership and names

Create reserves a new name exclusively. Open requires an existing object.
Use 1–63 ASCII letters, digits, underscores, dots or hyphens. Invalid names,
including embedded NUL, fail before lookup. A key collision can prevent
creation. Open checks the complete identity, size, creator, owner and mode
0600. An unrelated segment with a different identity fails validation.
Open first asks the kernel to copy the header from the process's own mapping.
A sandbox that blocks this call (Linux `process_vm_readv` or Darwin
`mach_vm_read_overwrite`) prevents attachment by name.
The protocol assumes cooperating peers. Other processes acting as the same
user can corrupt or impersonate a region.

The fixed zero-filled payload starts at generation 0. Size must be 1 through
1,073,741,736 bytes. The System V limit includes another 88 header bytes.
For example, a macOS host with a 4 MiB segment limit permits at most
4,194,216 payload bytes. Current kernel and aggregate limits can be lower.

Each successful attachment owns one mapping and one private heap handle.
Bind the Move value before calling methods. Write, edit and unlink require the
owner or a `borrow mut` parameter. Other methods accept a shared borrow.
Only len is Pure. Drop detaches. Unlink removes the name of that incarnation.
Current attachments remain usable. A new creation under the old name has
independent storage. An old handle cannot unlink its replacement.

## Snapshots and publication

Read copies the entire destination window and returns its generation.
Pass a mutable byte array, a writable window (including an alias
with that proven backing) or a forwarded `out` slice. A `borrow mut` slice or
unproven local alias alone is insufficient.
Use derived text and codec observations before the read, even for an empty
or failing read. Write accepts `str`, `string` or `slice<u8>`, including
binary zero. Each transfer makes exactly the requested copy without a
staging allocation. Offsets are zero-based. Empty windows at the end work.

Write checks the expected generation, publishes the full window and returns
the next generation. Even an empty write advances it. Every operation makes
at most one acquisition attempt. Read and write exclude each other across
all windows of a region. An error leaves the destination and payload intact.
A generation observation can become stale immediately.

## Scoped zero-copy access

Use `inspect` to compute a scalar from the mapped bytes. The action receives
the read-only window and generation. Its i64 return value becomes the
successful result. For example, the [child process](../../../examples/shared_memory.align)
checks for `ping` and returns the matching generation. It calls `edit` with
that generation to change one byte in place. Supply a named function
taking `borrow mut` for the edit. A normal return, even an early one,
publishes the window and returns the next generation. There is no rollback.

Both methods take a byte offset and count. Counts are nonnegative. A valid
empty window still calls the action once. No payload is staged and the
methods themselves allocate no heap storage. The action uses ordinary
Align operations and may have effects. End all uses of the slice, its
derived views and joined tasks within the action. A typed `view_le` still
requires a correctly aligned address and a whole number of elements.

All cooperating peers must honor the region lock. Even a different window
on another attachment is busy while the action runs. A nested attempt
fails immediately. Keep actions short and use `read_into` for independent
storage or work that must continue after release. Invalid inputs, stale
generations and busy regions never invoke the action.

## Errors

| Condition | Result |
|---|---|
| Invalid name, size, header, range or negative expectation | `Invalid` |
| Missing name | `NotFound` |
| Permission or ownership mismatch | `Denied` |
| Occupied key, busy transaction or stale expectation | `Code(EEXIST)`, `Code(EBUSY)` or `Code(EAGAIN)` |
| Publication after generation i64::MAX | `Code(EOVERFLOW)` |

Other failures use the normal OS error table. Code numbers are platform
specific. After a stale write read another snapshot before editing again.

## Recovery

A process that dies during a transfer or action can leave the region permanently
busy. Other processes can still open it, unlink it and start afresh. Never
assume partial data is valid. After failed attachment or interrupted
initialization an incomplete name may require administrator cleanup.
Names normally persist until unlink. Namespace destruction and host policy
such as Linux `kernel.shm_rmid_forced` can retire them sooner. Native callers
must preserve the IPC namespace while any handles are live.
