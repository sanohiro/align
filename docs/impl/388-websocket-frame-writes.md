# One write for a short WebSocket frame

`pkg.ws` wrote the header of a frame and its payload separately, and a close frame
in three parts. The connection has `TCP_NODELAY`, so each part was one system
call and usually one TCP segment. For messages of a chat or an event feed this was
most of the cost of sending.

A payload up to 16,384 bytes is now copied behind its header into one buffer and
written at once. A longer payload still goes to the socket from the memory of the
caller, after the header. This changes the former promise of `pkg-design/ws.md`
that no payload is copied: the copy of a short payload costs less than the
second system call.

| Boundary | Owner |
| --- | --- |
| Wire bytes at 0, 125, 126, 16,384, 16,385, 65,535 and 65,536 bytes | `handshake_fragment_ping_echo_and_close_run_end_to_end` |
| A failed reply wins over the protocol result | `protocol_ping_and_peer_close_reply_transport_failures_win` |
| A failed payload write after a written header | `a_failed_payload_write_after_the_header_wins` |
| Close codes, reasons, deadline | `apps_ws_close` driver suite |

## Decision

Keep. Apple M1, release build, loopback; the server sends 20,000 binary messages
and the client only reads. Time per `send_binary`, smallest of 5 runs.

| Payload | Before | After |
| --- | ---: | ---: |
| 20 bytes | 5.3 µs | 2.7 µs |
| 200 bytes | 5.0 µs | 2.8 µs |
| 1,000 bytes | 5.4 µs | 2.7 µs |
| 4,000 bytes | 5.4 µs | 2.8 µs |
| 16,000 bytes | 5.9 µs | 3.4 µs |
| 40,000 bytes, still two writes | 9.3 µs | 9.5 µs |
