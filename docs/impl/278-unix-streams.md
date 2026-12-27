# Plan 278 — filesystem Unix streams

## Public contract and implementation closure

The transport track in 07-roadmap gains blocking, filesystem-addressed Unix
streams on Linux and macOS. Constructors require std.net and count as import uses. Receiver operations
follow the TCP rule (type-directed, no redundant import required).
Connect, listen, accept and I/O are impure. Constructing stream wrappers
retains the existing Pure classification. There is no implicit unlink, address lookup, timeout,
abstract namespace, descriptor passing or datagram operation.

| Operation | Inputs, effects and errors | Owner and verification |
|---|---|---|
| `unix.connect(path: str) -> Result<unix_conn, Error>` | Borrow a nonempty absolute or relative UTF-8 filesystem path for the call. Reject embedded NUL and byte lengths at least the platform sun_path capacity (room for a terminator) as Invalid before socket creation. Use the process working directory and normal OS permissions and resolution. Connect once with no deadline. | Checked str view, including ordinary string coercion. Native align_rt_unix_connect returns a fresh boxed, close-on-exec fd owner or the existing io_error_to_status error. Native unix_streams tests cover invalid paths, missing path and a live peer. |
| `unix.listen(path: str) -> Result<unix_listener, Error>` | Same path checks and lifetime. Bind then listen once. Neither failure nor Drop removes or replaces a directory entry, including a stale socket. An application controls directory access and explicit cleanup. No permission changes. | align_rt_unix_listen, same publication and error rules. Test occupied regular file, second bind, socket left on close and path replacement. |
| `l.accept() -> Result<unix_conn, Error>` | Borrow a bound unix_listener. Retry the existing raw accept noise errors, surface exhaustion and other errors. No IP options. The freshly owned connection is independent of l. | align_rt_unix_accept. Test connection use beyond listener scope, repeated accepts and bad receiver. |
| `c.reader() -> reader`, `c.writer() -> writer` | Bound unix_conn only. Same borrowed fd, allocation of a stream wrapper, lifetime, I/O errors and per-write SIGPIPE policy as TCP. No new buffering or edge lifetime. | Existing ConnReader, ConnWriter, stream loan analysis and runtime. Test two-way bytes, borrower escape, temporary receiver, moved owner, and TCP-only methods rejected. |

- Runtime ABI uses the existing fd-only TcpConn and TcpListener native shells
  and their existing close/free exports for both families. The two open calls
  have i32(ptr,i64,ptr) and accept has i32(ptr,ptr). Check out first, then
  initialize it to null, then validate input (null, nonpositive or oversized
  length, UTF-8, NUL) before host effects. A nonnull path must denote at least
  length readable bytes when the length is admitted. Only status zero
  publishes one allocation. Null handle is Invalid. No retained input or
  global mutation. Existing allocation-failure policy. Audit declarations,
  export inventory and effects with runtime_abi and the native owner.
- Sema and HIR keep distinct Move types unix_conn and unix_listener. A strict
  UnixSocket node carries Connect, Listen or Accept and one borrowed operand.
  Validate the exact input, local authority for accept/streams, and nominal
  Result payload plus Error, including malformed checked programs. No extension
  of TCP endpoint/timeout dispatch. Cover all visitors including consumption,
  purity, region/loan analysis, depth, replay and monomorphization.
- MIR lowers each reachable argument once, then writes an out slot with the
  exact handle type on success. Reuse the status-to-Result branch and normal
  owning load, source nulling after moves, replacement and Drop. No handle
  copies, including through if/match/else, ?, map_err, loop joins, ignored
  results and early return. Producer/effect and LLVM lowering must agree on
  operand type, status, output and runtime symbol. Driver m11_net and checked
  HIR mutation owners exercise the new branches, sharing the existing Move
  cleanup controls. Test whole and split imported functions, cold and warm.
- Use the normal nominal interface and cache identity with distinct append-only
  graph tags (Scalar 66/67 and Ty 86/87 for connection/listener respectively,
  reserving 65 and 85 for Plan 277). No persisted socket contents. Update the
  canonical codec, type inventory, both net design languages, draft, digest,
  notes, settled register, roadmap and HIR/ABI ledgers. No performance promise.

One capability covers both ends and their shared cleanup proof. Even above
1,000 hand-written lines this avoids shipping unused native symbols, nominal
types without constructors or a transport without a round-trip owner.

## Design review resolutions

- Native creation immediately owns each successful descriptor. Set close-on-exec
  atomically on Linux and check fcntl on Darwin before publication (the existing
  concurrent-fork window applies). Capture errors before cleanup. Use zeroed
  sockaddr_un with family, NUL and exact length including the NUL and Darwin
  sun_len. Fresh aligned output storage cannot overlap inputs. unix_streams
  tests accept 103/107 bytes on macOS/Linux, reject 104/108, inject setup
  and listen failure, verify close and preserve any bound directory entry.
- Extend socket_observation to require current live accept input and a private
  output with a single producer and exactly one load on the status-zero edge.
  unix_socket_contracts mutates each property before whole and partition emission.
- Inherit Plan 17 collection restrictions. unix_stream_rejections checks
  collection, import and replacement with a live loan. unix_stream_roundtrip
  covers nested result cleanup and generic module return. The canonical field
  codec owner pins direct and Option tags independently of the decoder.

## Integration review of the ownership boundary

The shared native-result check is reopened for Plan 277. Counting loads of a
private slot misses extra uses of the loaded SSA value. Require the exact
success transfer produced by emit_open_handle_result (load, Ok, store), with
the payload and wrapper each used once across all statements and terminators.
validate_operand_availability checks uniqueness of all definitions including
status predicates and auxiliary results. Track transparent Use aliases back
to receiver loads for retirement, and reject restoring an expired owner from
its own load. unix_socket_contracts and watch_mir_ownership exercise these
invariants in whole and partition emission, including additional uses after
publication, duplicate predicates and retirement before a fresh receiver load.
This changes the producer proof only. Source ownership and the ABI are unchanged.
