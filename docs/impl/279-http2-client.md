# Explicit HTTP/2 client exchange

This extends the existing synchronous whole-response client. Plans 269 and
270 own TLS policy. The [client ownership ledger](std-design/http-client-composition.md)
owns the three handles. One new method selects the transport explicitly.

## Public contract ledger

| Boundary | Contract |
| --- | --- |
| Source | `cl.request_http2(req: http_request) -> Result<http_response, Error>` on a bound `http_client`, impure. No options. Evaluate and borrow the live client, then evaluate the request once and consume it at the call. Keep the receiver alive throughout argument evaluation. An earlier exit does no call or call-site move. The existing HTTP/1.1 methods and wire serializer are unchanged. This method always returns one complete response. [Plan284](284-http2-streams.md) owns multiplexing and streaming. No server, pooling, upgrade, protocol fallback, redirects, retries or push. |
| Inputs and order | Native ownership of a non-null request starts on entry, even on malformed calls. Null out is Invalid. Clear a writable out slot before validation. Reject null client or request. Use Plan269 destination validation first, including the scoped origin restriction (Denied). Require HTTPS (Invalid for ordinary plaintext). Validate the authority with the same DNS/IP and port grammar as a scoped origin. Require a nonempty token method other than CONNECT, an absolute path in visible ASCII excluding `#`, and a valid body limit. A missing path produces `*` for OPTIONS and `/` otherwise. TRACE rejects any explicit body. Bad grammar or limits are Invalid before socket I/O. No implicit URL encoding. |
| Headers | Use the existing request's UTF-8 text and arbitrary body bytes. Reject non-token names, caller pseudo-fields, host, content-length, connection, keep-alive, proxy-connection, transfer-encoding, upgrade, http2-settings, te and trailer case-insensitively. Values allow HTAB, SP and non-control UTF-8 bytes without leading/trailing HTAB or SP. No NUL in any text input. Lowercase names, retain order and duplicates, set :method, :scheme=https, :authority from the URL and :path. Emit a single decimal content-length exactly when a body was supplied, even if empty. Limit each name and value to 65,536 bytes. Limit request and response independently to 128 ordinary fields including generated content-length and 256 KiB of name + value + 32 bytes per field including pseudo-fields. Invalid before connect for request violations. |
| Transport | One fresh TLS connection per call. Reuse the existing verified system or private context, mandatory chain and DNS/IP identity check, SNI policy, client credentials and current CRL check. Use TLS 1.2 or later. Offer only h2 via ALPN, require that exact selection before application bytes. Missing or wrong ALPN is Invalid. No HTTP/1.1 idle connection or TLS session slot may be used or populated. Reject resumed sessions and verify the fresh peer chain and configured identity on each exchange. Disable TLS compression, renegotiation and post-handshake authentication. Use ECDHE with AES-GCM or ChaCha20-Poly1305 on TLS 1.2. No plaintext or h2c. Use the existing connect and per-I/O timeout rules including handshake, request positive timeout overriding the client default, zero blocking, existing SIGPIPE protection and transport status mapping. |
| Response | A single stream with push disabled. Require HTTP/2 validation by the pinned nghttp2 engine. Accept informational 1xx except 101 before one final status 200–599. Ignore informational fields and validated trailers, counting them in the cumulative field budget. Expose only final ordinary headers in wire order through existing first-match, ASCII-case-insensitive UTF-8 views. Reject invalid UTF-8 header values. Accept only a complete END_STREAM, no DATA body for HEAD, 204 or 304. Enforce a unique decimal content-length and exact body agreement where a body is allowed. Keep 4xx/5xx as successful responses. A premature close, malformed exchange, reset before completion, error GOAWAY, GOAWAY excluding this stream or missing final response is Invalid. A completed response survives later resets. |
| Resource and errors | Body cap is the smaller positive request/client limit or 1 GiB by default. Check an applicable declared length before storing body bytes, and every append before growth. Exceeding an explicit cap yields Code(-1), exceeding the default yields Invalid. Bound incoming HTTP/2 wire work to the selected cap plus 8 MiB, including framing, controls, padding and compressed headers. Header or wire excess is Invalid. Preserve TLS and I/O errors, including Denied and Timeout. Protocol refusals are Invalid. Engine setup/allocation failure is Code(0). Return no partial response. A success owns its spans and bytes independently from both inputs. All other paths drop partial storage. Existing response getters borrow that handle until Drop. |
| Identity and mirrors | Use a closed compiler-owned protocol selector on the existing HttpClientRequest HIR and MIR forms. A24 adds `HttpClientRequestHttp2`, `i32 @align_rt_http_client_request_http2(ptr client, ptr moved_request, ptr out)` with the same HostState effect contract and status decoder as the original. No new public type, parameter mode, interface tag or serialized grammar. Source, compiler, runtime archive and Cargo.lock inputs invalidate changed builds. The pinned libnghttp2-sys crate compiles its own C sources into the static runtime on macOS arm64 and Linux x86_64/arm64. No new system link flags or ambient library lookup. Synchronize draft, language digest, design notes, Settled, Plans19/20, std-design/http, http-client-composition, guide chapter 18 and their Japanese mirrors. |

## Implementation closure matrix

| Area | Proof and regression owner |
| --- | --- |
| Compiler | Preserve checked HIR validation of exact local client, request, outcome and child order. Preserve receiver liveness, source nulling, cleanup and consumption through branch, loop and early-exit paths in the existing shared lowering. Driver `http2_client` covers rejection, imported generic replay, both protocols, return through Result, branches, propagation and use after move. Existing `http_client_composition` covers Move and Drop through nested control and client replacement. Check both LLVM calls and cache separation. |
| Native | No new exposed handle. Authenticate request fields and budgets before connect, take ownership once on every outcome, use exclusive per-call callback state and synchronous library memory I/O. Destroy the session before callback state and body storage, close SSL and descriptor before leaving the thread SIGPIPE guard. Runtime `http2_tests` covers validation order, null/out edges, header/body limits, response assembly, truncation, reset and flow control. ABI registry and native audit own inventory and effects. |
| TLS | Extend the existing local OpenSSL server fixture with negotiated h2 and independent frame bytes. Runtime TLS owners cover actual verified requests, payloads, wrong ALPN, timeout, host or trust rejection and isolation from HTTP/1.1 on the same client. Retain Plan269/270 owners for credentials, revocation and session lifecycle. A runnable source example uses the same API. |
| Scope | The protocol selector, native transport, policy validation and executable endpoint must land together. An isolated method without its verified transport cannot serve a consumer. The change may exceed 1,000 lines because native callback lifetime, protocol and TLS fixture owners need to cross the same boundary. No latency or throughput promise. |

### Reopened axis — duplex progress and terminal state

The connection remains private and nonblocking after the handshake. These
checks refine the existing per-operation deadlines, Invalid status and
one-way TLS cleanup. No source, ABI, handle lifetime or cache change.

| Invariant | Implementation and regression owner |
| --- | --- |
| Independent stalls | Arm the write budget when a nonblocking send stalls. Only a positive socket write retires it. Read progress, queued controls, readiness notifications and interrupted calls cannot extend it. Apply an independent read budget when waiting for input. Check active budgets even on a busy iteration and poll for the shortest remainder. A zero timeout leaves both unlimited. `backpressure_and_inbound_progress` fills one direction of a nonblocking socketpair to EAGAIN, sends real HTTP/2 controls in reverse, and checks the deadline at exact monotonic instants. This isolates kernel backpressure from TCP window autotuning. |
| Terminal state | After every admitted input prefix, preserve an already validated END_STREAM first. Propagate callback errors and detect protocol termination queued internally by nghttp2 before waiting on a backpressured socket. Inspect queued control output even when earlier ciphertext is pending. A local GOAWAY or RST_STREAM before completion is Invalid. A graceful peer GOAWAY covering stream 1 still allows a valid response. `backpressure_and_inbound_progress` sends a length violation after the stall. `upload_flow_control_and_early_final_response` retains graceful GOAWAY and early completion controls. |
| Wire accounting | Feed at most the remaining wire bytes. A completed prefix wins over extra bytes coalesced by TLS. Exhaustion without completion is immediately Invalid. `wire_limit_at_completion` covers split and coalesced final HEADERS plus reset, and one missing byte. `bodyless_lengths_and_wire_work` retains the real encrypted excess control. |
| Orderly shutdown | On completion with no outstanding ciphertext, restore the socket write BIO with an owned reference so normal one-way SSL shutdown can send close_notify. Never skip ahead of buffered ciphertext, block on shutdown, wait for peer close, or replace a completed response with a teardown error. Both BIOs and the descriptor still close exactly once under the signal guard. `tls_and_session_isolation_with_final_headers_and_trailers` verifies clean peer shutdown on TLS 1.2 and 1.3. `upload_flow_control_and_early_final_response` verifies an early response can complete without draining the upload. |

## Strategy review resolutions

These implementation details fix the native and ownership boundaries reviewed before coding.

- Use the shared source-place reservation from the HTTP setter action for
  client operations, including the existing request, stream, get, post,
  batch and configuration methods. The bound client cannot be consumed
  or replaced by a request-producing helper. Retire only that action's
  reservation. Stream lifetimes remain independent. Driver `http2_client`
  crosses both protocol selections, move, replacement and ordinary reuse.
- On each HTTP/2 SSL disable compression, renegotiation and post-handshake
  authentication. Permit TLS 1.2 ECDHE with AES-GCM or ChaCha20-Poly1305
  and ordinary TLS 1.3. Verify the full certificate interval including
  configured client credentials through Plan270's existing certificate
  checker without looking up a ticket. Reject any resumed handshake.
  Check the Linux signal mask, macOS socket protection and both positive
  timeout installations before handshake. Close on setup failure. Test
  policy isolation, unrequested credential expiry and selected ALPN.
- Pathless OPTIONS uses `*`. Explicit `/` remains `/`. Reject a body on
  TRACE, including an explicitly supplied empty body. Use
  [RFC 9113 sections 8 and 9](https://www.rfc-editor.org/rfc/rfc9113.html#section-8).
  Pin libnghttp2-sys 0.1.13 (nghttp2 1.68.1). Configure the 256 KiB
  outgoing header block bound and at most 16 incoming continuations.
  Each field name or value has a 65,536-byte cap. The library's HPACK
  encoded string bound applies separately. Register a rejecting
  [invalid-header callback](https://nghttp2.org/documentation/types.html#c.nghttp2_on_invalid_header_callback).
  Reject pseudo-fields and framing fields in trailers. Count delivered
  fields including ignored blocks. nghttp2 normalizes a zero
  content-length on 204 to absence. Its mandatory syntax checks,
  including signed 64-bit content-length overflow, precede body limits.
  For an admitted decimal length, apply the explicit cap before DATA.
- After the verified handshake retain the socket read BIO, use a
  nonblocking fd and transfer a private memory write BIO to the SSL.
  Interleave receive, flow-control updates and sending one queued frame
  at a time. Poll readability even during write backpressure. Bound each
  stall using the configured timeout. Keep incomplete TLS output bounded.
  Complete immediately on a validated final END_STREAM even during an
  upload. A later reset including NO_ERROR cannot invalidate completion.
  Before completion reject resets and GOAWAY excluding the request or
  indicating error. A graceful GOAWAY covering the stream permits
  completion. No retry. The native TLS owner exercises an early reply
  followed by reset, upload window exhaustion and continued download.
