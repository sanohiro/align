# Server-sent events in runs

The event stream of `std.http` asked the body decoder for one payload byte at a
time, although a whole receive window was already in memory. The reason is the
publication rule: an event ends at a blank line, and the decoder must not
consume the bytes after it.

Only a line end can publish an event, end a line or start the next one. The
stream now looks for the next line end in the received bytes and hands
everything before it to the same decoder at once, which writes straight into
the pending block. Line ends, a possible byte order mark and chunk framing still
take the general step.

| Rule | Why it holds |
| --- | --- |
| No byte after an event is consumed | a run stops before a line end |
| Work limit for one call | a run is not longer than the remaining allowance |
| Chunk framing limits and errors | a run starts only inside payload; the decoder stops or fails at the same byte. Framing after a run stays in the window, so the check at the work limit reads on until framing which arrived in part is complete |
| A failure publishes nothing | a run never contains the end of an event, so an error anywhere in it has the former result |

| Boundary | Owner |
| --- | --- |
| Same events, end and status for arbitrary text, chunk division and body limits | `http_sse_received_runs_match_the_bytewise_decoder` |
| Body limit inside of a line, for a chunk and for a body which ends with its connection | `http_sse_explicit_body_limit_precedes_publication_and_is_stable` |
| Body which ends exactly at the work limit, with its chunk framing divided at every byte | `http_sse_exact_work_limit_completes_divided_chunk_framing` |
| Receive window, work limit, pooling, timeout, rollback | existing `http_sse_*` owners |
| Source behavior | `http_sse_stream`, `http_read_stream` driver suites |

The generated cases ran against the former loop as well: status, limit and
published events were equal for all 240.

The last chunk framing was also a former defect: when a body ended exactly at the
work limit and two or more bytes of its final framing arrived later, `next`
returned `Error.Invalid` for a complete body. It returns `None` now, as the
contract in `std-design/http.md` states.

## Decision

Keep. Apple M1, release runtime, loopback server which writes the complete
body, CPU time of the client thread, smallest of 7 runs.

| Event | Framing | Before | After |
| --- | --- | ---: | ---: |
| 17 bytes | fixed length | 214 ns | 78 ns |
| 17 bytes | one chunk each | 234 ns | 102 ns |
| Chat completion token, 167 bytes | fixed length | 1,884 ns | 250 ns |
| Chat completion token, 167 bytes | one chunk each | 1,897 ns | 269 ns |
| Japanese text, 163 bytes | one chunk each | 1,883 ns | 327 ns |
| 2,008 bytes | one chunk each | 21.3 µs | 1.8 µs |
