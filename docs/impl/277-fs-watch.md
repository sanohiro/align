# Non-recursive directory watches

## Public contract ledger

The prerequisite is the [retained filesystem boundary](45-retained-byte-tree-plan.md).
Both operations require `import std.fs`, are Impure and take exactly the required
inputs below. Linux and macOS are supported. The runtime owns all OS interaction.
There are no options, ambient settings, callbacks, background tasks or CLI changes.

| Surface | Contract |
| --- | --- |
| `fs.watch(path: str) -> Result<fs.watcher, Error>` | Borrow UTF-8 path for this call. Validate and open as for `fs.open_directory`, register a wake source, scan the immediate children for a baseline and return the live Move owner. No initial events. |
| `watcher.next() -> Result<fs.watch_event, Error>` | Exclusively borrow a named owned local or `borrow mut` receiver for one blocking call. Return one queued event, wait for an observable difference, or report an error. No EOF or deadline. |
| `fs.watch_event` | Ordinary Move record in declaration order, `path: array<u8>`, `kind: fs.watch_kind`. Both fields are always present. Path is one nonempty raw basename relative to the retained directory, without a terminator. It survives next and watcher Drop. |
| `fs.watch_kind` | Ordinary Copy sum with exactly three payload-free cases in order, `Created` (0), `Modified` (1), `Removed` (2). |

The watcher follows `fs.dir_cursor` ownership. The opaque pointer is never exposed.
It moves through locals, calls, returns and supported enclosing records, sums,
Option and Result. Existing Move restrictions on direct collections, tuples,
boxing, globals, captures, parallel transport and extern declarations apply.
There is no explicit close method. Drop releases every remaining queued name,
snapshot and descriptor once, ignoring close errors. Moved-from null Drop is inert.
The watcher retains neither the caller's path nor a borrow of any Align value.

### Observation and loss

Each scan enumerates a new independent stream opened relative to the same
descriptor and checked for matching kind, device and inode. Renaming or replacing
the root pathname never retargets the watcher. Skip only dot and dot-dot.
Read child metadata with no-follow `fstatat`, without opening the children.
An ENOENT between enumeration and observation omits that observation. For
repeated names within a scan the last successful observation wins. A scan is
not atomic under concurrent mutation. An observed zero root link count is
NotFound. A failed scan publishes no partial events.

Compare consecutive completed scans by exact basename bytes. For each name
in unsigned byte-lexicographic order, presence only in the later scan yields
Created, presence only in the earlier one yields Removed. Presence in both
yields Modified only when the following observation differs.

* Compare kind, device, inode and mode (07777 mask) for every entry.
* For non-directories also compare link count, size and modification and
  status-change times including nanoseconds, using the plan 45 conversions.
  Ignore access time. This suppresses directory churn from grandchildren.

A same-name replacement thus produces one Modified when distinguishable.
A rename to a new name yields Removed and Created in name order. There is no
rename pairing, recursive traversal, symlink following or content digest.
Drain the entire batch before scanning again. Events describe observed
differences. Transient changes, identical observations and intermediate writes
can coalesce or disappear, including during initialization and queue draining.
Applications needing a complete history cannot infer it from these events.

With no pending batch, scan immediately. While unchanged, wait for a native
hint or a 250 ms wait timeout, then rescan. The timeout is internal and gives
no delivery latency guarantee. Linux uses a private CLOEXEC nonblocking inotify
instance targeting the retained descriptor through `/proc/self/fd` (requires
accessible procfs). macOS uses a private close-on-exec kqueue with a vnode
filter on the descriptor. Hints only shorten waits. Coalesced hints, inotify
queue overflow and a missing child-content hint all use the same reconciliation
by full scan. Native names and ordering never enter the event stream.
No process-global state changes. Linux registers only IN_CREATE, IN_DELETE,
IN_MOVED_FROM, IN_MOVED_TO, IN_MODIFY, IN_ATTRIB, IN_CLOSE_WRITE, IN_MOVE_SELF
and IN_DELETE_SELF with IN_ONLYDIR. One poll consumes at most one 4096-byte
read. No read-only access, open or close notification wakes another scan.
macOS subscribes to NOTE_WRITE, NOTE_ATTRIB, NOTE_RENAME, NOTE_DELETE and
NOTE_REVOKE with EV_CLEAR and consumes one event per wait.

### Admission, errors and allocation

Apply plan 45 numeric checks in order, output extent/alignment, then owner
extent/alignment or input address and length (including terminator capacity),
then output disjointness from the owner shell or input. Invalid leaves scratch
and watcher untouched. Live provenance and fresh, writable, exclusive output
remain caller obligations. After admission zero scratch before all other work.
Malformed UTF-8, NUL or invalid root syntax is Invalid before OS calls. Accept
`.`, `/` or nonempty components with one optional leading slash and no empty,
dot or dot-dot components. Apply plan 45 no-follow admission and post-observation
race mapping at every component. Constructor errors follow operation order,
including registration before baseline. Roll back all partial state on error.

For next, first return an already cached failure, otherwise drain pending
events before observing any new fault. Native wait interruption or a nonblocking
hint read with no data causes a rescan. Other wait, descriptor, enumeration,
stat or conversion failures stop at the first error and terminalize the watcher.
On Linux, POLLNVAL yields EBADF before POLLERR or POLLHUP yield EIO, then
POLLIN permits a read. Unexpected readiness or a zero-length read yields EIO.
Any nonempty hint block triggers a rescan. On macOS, EV_ERROR takes precedence
and uses its positive i32 data errno, otherwise Invalid for malformed error data.
NOTE_REVOKE yields EIO, then NOTE_DELETE yields NotFound, then unexpected
EV_EOF yields EIO. Other events trigger a rescan. A wait timeout always rescans.
Apply plan 45 status conversion (including NotFound, Denied, Code(errno) and
Invalid for representation or identity failures). A repeated valid next after
failure returns the identical status without OS work. Error leaves admitted
scratch zero. Cleanup never replaces the primary error.

Opening allocates temporary path storage, a native shell and the baseline.
Scanning uses transient directory storage and native ordered maps proportional
to the entries and name bytes in the two observations, plus at most one event
per distinct name in a batch. No event history accumulates between scans.
Each successful next transfers one newly allocated Align heap array, including
inside an arena. Ordinary recursive Drop owns it. OOM follows the existing hard
error policy. No benchmark or resource threshold is promised.

## Compiler, native ABI and identity

Extend the closed FsTree table by appending Watch (one Text operand) and
WatcherNext (one exclusive FsWatcher operand). Check the exact reserved record
and sum schemas globally, including names, qualified source names, uniqueness,
order, types and payload absence. Recompute ordered operand and result types,
effects and receiver authority at HIR validation. MIR uses `FsTreeOutput::Owner`
with an exact FsWatcher slot for Watch and the exact owned watch_event slot
for WatcherNext. Require fresh disjoint scratch, an i32 status and ordinary
Result construction on the corresponding branch. Extend the native observation
proof for both operations. A watcher must be live on every incoming path and
loaded from the current receiver without intervening consumption, reset or Drop.
Each scratch slot has a single writer and one whole-value transfer on the
unique status-zero edge. Reject projected writes and reads, extra transfers,
reversed and bypassed guards, and exposure through aliases. LLVM uses these runtime
keys with existing signature shapes and no new pointer attributes.

| Symbol | Key | ABI |
| --- | --- | --- |
| align_rt_fs_watch | FsWatch | A08 i32(ptr path, i64 len, ptr out_owner) |
| align_rt_fs_watcher_next | FsWatcherNext | A19 i32(ptr owner, ptr out_event) |
| align_rt_fs_watcher_free | FsWatcherFree | A62 void(ptr owner) |

All three keys use HostState, Unstated argument memory, no parameter
attributes, no fresh return and no divergence attribute. Pointer escapes in
table order are [0, 2], [0, 1] and [0]. Only free releases its handle
(HandleOnly). The other two operations release nothing.

Owner scratch is one native pointer. The ordinary event is 24 bytes aligned
to 8, with array pointer at 0, i64 length at 8 and u32 kind at 16 on the
supported 64-bit targets. Trailing padding carries no meaning. There is no
native persisted format. Canonical graph leaf encodings for FsWatcher are the
single bytes Ty [85] and Scalar [65], with no payload. Test complete independent
vectors under existing framing in both directions, including malformed lengths.
Use existing nominal record/sum identity with complete reachable definitions,
normal imported interface reconstruction, compiler build fingerprint and MIR
body identity. Only runtime observations depend on filesystem state.

## Implementation closure matrix

| Boundary | Implementation and owner |
| --- | --- |
| Formation and authority | Sema import, method and opaque Move inventories. Driver `fs_watch::ownership_and_errors` covers wrong types, shared next, consumed receivers and early exits. HIR `retained_tree_records` covers malformed children and operations. Extend `opaque_sum_collection_exclusions` and `retained_tree_hidden_collection_owners` for recursive forbidden carriers. `lifecycle` retains the supported record-array case. |
| Move, nulling, replacement, return and Drop | Reuse the existing owning pointer and recursive aggregate paths, including heap provenance. Driver `fs_watch::lifecycle` exercises branches, if, match, else, ?, map_err, loop joins and early returns with allocation and descriptor checks. |
| Identity, changes and loss | Runtime `fs_watch::tests` covers no-follow admission, retained rename, raw names, sorted differences, replacement, non-recursion, timeout reconciliation, root loss, cached failures and scratch precedence. Driver `fs_watch::round_trip` checks exact event type, all kinds and independent name lifetime. Native `idle_scan_and_timeout` drains hints before scanning. Native `delayed_change_and_root_loss` checks blocking next with a delayed atomic install, content write, unlink, root removal and repeated NotFound. |
| Interface and cache | Driver `fs_watch::transport` covers imported signatures, generic transport, whole/per-unit runs and reuse. Canonical graph owners pin both leaf tags and malformed framing. |
| Native boundary | Existing HIR and LLVM `retained_tree_mir_gate` owners exercise malformed schemas, output cases and exact slot types. MIR `watch_mir_ownership` checks receiver retirement through an alias, private slots, single-use payload and Result transfer, and guard mutations in whole and partition mode. LLVM `watch_event_layout` checks target data against native `layout_and_admission`. ABI registry, declaration golden and exports cover every symbol. Runtime `failures_and_cleanup` and `wake_precedence` check rollback, mixed native results and bounded wake handling. |

A single capability joins the otherwise unusable opaque type, two operations,
native backends and owner checks. The compiler inventories and independent
negative controls can take this beyond 1,000 handwritten lines. Splitting them
would duplicate the native output and ownership proof while exposing no usable
intermediate consumer. There is no new control-flow form or lifetime strategy.

Propagate the public contract to draft.md, language-spec, design-notes,
open-questions Settled, the roadmap, fs design in English and Japanese, and
the HIR and runtime ABI ledgers. Signatures above use declaration notation.
Executable examples belong to the driver fixtures.

## Reopened native result and receiver boundary

The integration review found that a check local to the successful load
cannot establish initialization on all paths or ownership through aliases.
Plans 277 and 278 now form one delivery boundary. The private transfer
validator and its complete set of callers must land and be tested together.
Keeping two implementations would duplicate this proof and leave the first
set of callers with a weaker contract.

| Invariant | Closure |
| --- | --- |
| Both branches initialize the same Result | Validate the canonical Ok and Err transfers and their single shared join. Require private incoming edges, a common slot and a joined load. Check use counts globally. Exercise missing Err store, substituted destination and diverted edge in both producer modes. |
| Only the designated call can use scratch as native storage | Inventory explicit output slots, base slots, reservations and all four RNG state writers, in addition to ordinary slot operations and borrowed operands. Reject collisions even outside the call block. |
| Receiver identity survives transparent copies | Consume each tracked argument only at its parameter store. Follow load and Use aliases. A move into another slot retires its previous receiver. A later drop or re-store cannot restore that identity. Exercise argument drop, slot move, alias drop and re-store. |
| Exclusive observation | Check the receiver's projection binding authority as well as its parameter mode in checked HIR. A shared match payload cannot call next. |
| Executed cleanup | Require a successful return witness after observing an allocated event with pending siblings. Propagate every operational failure through map_err. |

The shared MIR owner is watch_mir_ownership, with unix_socket_contracts and
socket_observation_schemas_and_output_producers as positive and negative
controls. The HIR owner is watch_mir_ownership and the executable owner is
fs_watch::lifecycle. No language, platform or ABI change follows from this proof.
