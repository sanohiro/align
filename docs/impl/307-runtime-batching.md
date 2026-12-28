# Response storage, SSE decoding and worker demand

These trials keep the public types, ABI, runtime allocation provenance and
cleanup of [Plan 299](299-runtime-io.md) and the claim protocol of
[Plan 295](295-worker-overhead.md). No MIR, generics, interface, per-unit or
whole-program change. All branches, loops, returns, moves, slot nulling,
replacements and Drop still use the same runtime owners. No new unsafe runtime code.

## Implementation closure

| Trial | Invariants and boundaries | Runtime owners |
| --- | --- | --- |
| Response headers | Validate before appending. Copy lossy UTF-8 name/value bytes into one builder-owned string, preserving delimiters and duplicates. Store offsets at UTF-8 boundaries as fields are appended, never parse back the wire format. Reject forbidden fields on send, preserving separate 101 checks. Reuse the contiguous bytes in both head writers. Keep body storage, consuming error paths and request transfer unchanged. Count both capacities in the requested-live probe. | `http_response_header_storage_preserves_wire_and_ownership`, `http_serialize_reserves_exactly_what_it_writes`, `http_upgrade_`, `http_respond_stream_` |
| SSE | Iterate valid runs and malformed maximal subparts via slice UTF-8 chunks in both passes. Keep checked sums and destination slices, publication and failure state. No new scratch or output allocation. | `http_sse_lossy_runs_match_standard_replacement`, `http_sse_utf8_replacement_and_output_capacity_are_byte_exact`, `http_sse_whatwg_fields_utf8_lines_and_atomic_state` |
| Worker demand | Count starting and running workers under the FIFO mutex. Reserve only unmet demand up to the existing worker cap. Start outside the lock and wake parked workers for queued work. Preserve eager task publication before wait, caller draining, nested progress, panic handling, late helpers and result cleanup. Thread creation failure remains fatal. No shrink or new synchronization object. | `par_pool_`, `tg_`, `par_map_` with normal and one-worker pools, including probe owners for empty batches and idle waits |

Compare optimized local kernels for 0/1/6/32 headers, SSE valid and
malformed runs, and fresh plus repeated one- and many-job submissions.
Compare exact outputs and allocations or started threads before adoption.

## Local comparison

Compare `219b1fc4` and the candidate on Apple M1 with Rust 1.96.1.
Times are local observations. Each pair alternates order.

### Response headers

[fasthttp's response writer](https://github.com/valyala/fasthttp/blob/v1.59.0/header.go#L2350-L2408)
appends fields to one byte sequence. Align can prepare this sequence at
insertion, since the builder owns the fields and does not expose mutation
of earlier fields. Keep two end offsets per field so Upgrade still checks
the original names and values. Start the first line allocation at 64 bytes.
An exact first reservation cost extra growth on the six-field case.
The empty builder grows from 56 to 80 bytes on this target. One small
field uses 208 bytes including both capacities, down from at least 248.

Call the release runtime ABI to build and free a response, without socket
I/O. Repeat the six `align-voice` audio response headers as needed, using
a 16-byte result ID and 64-byte digest. Take the median of 51 paired
thread CPU samples. Count allocations and reallocations in a separate
optimized Rust probe that also serializes the closing head and checks
all wire bytes against the baseline.

| Fields | Builder ns before | Builder ns after | Allocations including head before | After |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 18.66 | 19.23 | 2 | 2 |
| 1 | 142 | 122 | 5 | 4 |
| 6 | 710 | 698 | 16 | 7 |
| 32 | 3,908 | 3,408 | 70 | 12 |

### SSE receive

Use [Rust's lossy UTF-8 partition](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/string.rs#L608-L631)
to visit each valid run in one step. Time both length and write passes
from the runtime sources compiled with `rustc -O`, reusing a destination
and comparing every output to `String::from_utf8_lossy`. The median of 21
paired samples for 4,096 ASCII bytes fell from 36.7 to 3.38 µs and for
4,096 invalid bytes from 59.4 to 23.1 µs. A first iterator adapter had
slowed the all-invalid case, so both passes now share a direct callback.

### Worker demand

[Tokio's blocking pool](https://github.com/tokio-rs/tokio/blob/96a844a2f519b94690bba31e7f7d526339e3933f/tokio/src/runtime/blocking/pool.rs#L438-L505)
checks available workers before growing. Align keeps workers for the
process lifetime. Each submit reserves the gap between queued plus busy
work and all started or starting workers, bounded by the existing cap.
The mutex covers the reservation and every job claim. Starting happens
outside the mutex. New workers inspect the queue directly, so only the
remaining jobs need notifications.

Call the release task-group ABI from creation through teardown. Check
each private byte slot was incremented exactly once. Use 51 fresh
processes per case and record the medians of wall time and additional
live threads reported by Mach. Process startup is outside the timer.

| Tasks | Cold µs before | After | Threads before | After |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 124 | 51 | 8 | 1 |
| 8 | 150 | 101 | 8 | 4 |
| 32 | 223 | 200 | 8 | 7 |

The reduction is specific to cold use. Sustained bursts still reached
eight workers. Warm timings moved in both directions in three repeated
runs of 51 paired 500-group batches. For example, the eight-task median
went from 5.08 to 8.90 µs in one run and 11.53 to 10.45 µs in another
with concurrent builds. Treat steady-state throughput as unresolved.
