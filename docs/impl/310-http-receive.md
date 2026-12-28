# Direct HTTP/1 fixed-body reads

[Go's buffered reader](https://github.com/golang/go/blob/go1.25.0/src/bufio/bufio.go#L204-L227)
and [Rust's buffered cursor](https://github.com/rust-lang/rust/blob/1.96.0/library/std/src/io/buffered/bufreader.rs#L323-L349)
receive large reads directly into the destination after draining lookahead.
[http_fetch](../../examples/http_fetch.align) and the LLM model downloader
both supply 65,536-byte windows. The baseline HTTP/1 stream receives every
payload into 32 KiB scratch, then copies it into the caller's window.

Keep the [raw stream contract](std-design/http.md) and [SSE receive
rules](104-sse-receive-window.md). Change only the destination of one
existing synchronous receive. Let N = HTTP_CLIENT_READ_CHUNK = 32,768.
Select the caller's spare prefix only on a raw read with an active stream,
empty scratch, zero written, a caller window of at least N, a computed
wire limit of N, and fixed remaining length R > N. Thus even the largest
possible result leaves a positive remainder. All completion and residual
handling stays in the existing scratch path. Keep the fixed scratch allocation.

## Implementation closure and safety

| Boundary | Invariant and implementation | Regression owner |
| --- | --- | --- |
| Admission | Preserve the ABI's pointer checks, count and logical length reset, raw-mode check and nonzero published capacity C within backing capacity. Clear storage and borrow only the first C spare bytes. No exposure of allocator slack. Completed and failed streams return their existing result before I/O. | `http_read_stream_ffi_validation_precedes_request_consumption_and_stream_work`, driver `zero_capacity_buffer_aborts_before_stream_read_abi` |
| Selection | In `read_body_step` consume retained head/body bytes first and return immediately on positive payload. Use the same `stream_read_limit` clamped by the same wire bound. Require raw mode, no deferred completion or SSE allowance, and the conditions above. Smaller C, chunked, close-delimited, head, bodyless, SSE and its empty-output probes retain scratch/framing behavior. Whole-response and HTTP/2 receivers are independent. | `http_read_stream_direct_fixed_windows`, existing `http_read_stream_dechunks_and_close_delimited_completes_at_eof`, `http_sse_receive_window_` owners |
| Native destination | The exclusive `BufferStorage::with_mut` borrow covers the whole call. Use the exact writable `MaybeUninit<u8>` prefix and its length, with a raw byte pointer only during synchronous `Conn::read_raw`. Never form initialized references over spare storage. The live connection, stream, scratch, caller buffer and count slot are disjoint. No resize, retained pointer, new allocator or native binding. | Direct-window owner checks actual destination, capacity, complete prefix and untouched tail beyond the request. `https_read_stream_direct_fixed` exercises a multi-record body. |
| Transport | Keep one transport dispatch and one handling of EOF/errors. Plain `read` retries EINTR and maps timeout as before. TLS retains its per-call SIGPIPE guard, SSL_read, unchanged pointer and width across WANT retries, timeout snapshot and existing EOF/error classification. N fits c_int. Move the scoped test-only read-window observation to the common receive boundary so both destinations remain visible. | `https_read_stream_direct_fixed`, `https_read_stream_dechunks_and_reuses_the_live_tls_connection`, `http_read_stream_timeout_is_stable_after_the_connection_closes`, `http_sse_receive_window_` |
| Count and commit | A successful native read initializes exactly the prefix of length n. Reject zero or n > limit on the direct Data path before accounting or publication. Then 1 ≤ n ≤ N ≤ C and n < R. Share the fixed-payload transition with `feed_stream`. Charge n once through `stream_charge_payload` with checked u64 addition and the explicit limit. Only success advances the state to Fixed(R − n). The general transition still supports zero remainder on the scratch path. Return Payload(n) immediately even for a short read. The ABI alone sets initialized length, logical length and i64 count after success. No second receive, scratch advance or copy. | `http_read_stream_direct_fixed_windows`, `http_streaming_content_length_is_u64_bounded_without_body_allocation`, `http_read_stream_explicit_body_limit_is_exact_and_stable` |
| Failure | Preserve constructor rejection of excessive Content-Length. Map charge overflow to Invalid and body excess to the existing body-limit status. Incomplete fixed EOF remains Invalid via `finish_eof`. Transport errors keep their status. Every active terminal error calls `fail`, closes once without pooling and latches the result. The caller sees zero length and count, even if bytes were physically written. Repeated calls return the same status without I/O. | `http_read_stream_direct_fixed_failure` covers truncated input and a forced accounting failure after receive. Existing `http_read_stream_error_is_stable_and_never_publishes_partial_bytes` and timeout owners |
| Completion and lifetime | R ≤ N retains the exact current streaming width, min(N, min(R,C) + [R ≤ C]). The extra residual probe is possible only when it fits, including the existing clamp at R = N. Keep `finish_success`, self-delimitation, keep-alive, scratch residual, TLS pending, client/session policy and Drop unchanged. Early Drop after direct progress closes without pooling. A logical raw prefix disables SSE suffix BOM stripping through the same cumulative count. | Direct-window and TLS owners, `http_read_stream_exact_completion_pools_and_incomplete_drop_closes`, `http_read_stream_pool_residual_and_stale_retry_matrix`, `https_conn_detects_openssl_pending_plaintext`, `http_sse_raw_prefix_disables_suffix_bom_stripping` |
| Compiler and ownership | No type formation, validation, ABI, MIR, effect, interface, generic, whole-program or per-unit change. Construction, moves, source nulling, replacement, return, branches, loops, early exits, `?`, `else`, `match`, `map_err` and Drop use the same owners. The stream retains the same shared client borrow and fixed allocation. The caller retains exclusive ownership of the output. | Driver targets `http_read_stream` and `http_sse_stream`, including the actual 131,073-byte fetch and early 257-byte output |

## Local comparison

Use the same optimized C client to call the baseline (8d6ec452) and
candidate release runtime on an Apple M1. The local peer withholds the
16 MiB binary payload until after the client receives the response head.
Compare the complete body byte for byte in two untimed pairs before each
of three runs of 31 alternating timed pairs. Measure client thread CPU and
elapsed time from body release through the terminal read, excluding setup
and teardown. Each column below reports its own median across 93 samples.

| Body and caller window | CPU ms before | After | Elapsed ms before | After |
| --- | ---: | ---: | ---: | ---: |
| Fixed, 64 KiB | 4.29 | 4.09 | 10.01 | 10.16 |
| Fixed, 4 KiB | 6.71 | 6.55 | 11.46 | 11.31 |
| Close-delimited, 64 KiB | 4.37 | 4.39 | 10.12 | 10.19 |

For the 64 KiB fixed case, derive the staged byte count from each actual
return length and the remaining body at entry. The peer sends no body
bytes with the head. The baseline stages all 16,777,216 bytes. The candidate
stages a median of 18,144 bytes, leaving 16,759,072 bytes received directly.
The direct-window owner changes the first scratch byte before each receive
and checks that only scratch reads replace it. It also checks the initialized
output prefix, a prefilled tail, accounting and requested width. The TLS
owner exercises direct progress and connection reuse across two responses.

The median number of positive reads shorter than 32 KiB was 343 before
and 355 after. The controls retain all their staging. CPU and elapsed
times varied across runs, including on the controls. The demonstrated
improvement is the eliminated copy on eligible reads. These measurements
establish no throughput improvement or reduction in reserved memory.
