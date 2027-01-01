# Round trips of `pkg.kv`

`pkg.kv` wrote a request in parts: three for `get` and `delete`, five for `set`.
The connection used Nagle's algorithm, because `std.net` left it on. The
second part of a request then waited for the acknowledgement of the first, and
the server, which had no complete request to answer, delayed that
acknowledgement. On Linux this delayed a short command by about 40 ms, and a long `set`
occasionally. A reply value was
read byte by byte, with one checked view and one append for each byte.

* A `tcp_conn` now has `TCP_NODELAY`, set beside keepalive for `connect` and
  `accept`. `std.http` already did this for its own connections.
* A request whose key and value have together up to 16,384 bytes is assembled in
  one buffer and written once. A longer one is written in parts as before,
  without a copy of the key or value.
* The payload of a `get` is appended in the pieces the reader received. The
  length line, status lines and error text are still read by byte.

| Boundary | Owner |
| --- | --- |
| Socket options of both ends | `tcp_streams_send_partial_segments_without_delay` |
| One write for a short request | `pkg_kv_alloc`, `pkg_kv_control`, `pkg_kv_faults` |
| Equal bytes of joined and parted requests | `exact_request_bounds_preserve_streaming_key_and_value_writes` |
| No copy of a long key or value | the MIR check in the same test |
| Reply grammar, fragmentation, exact consumption, one visit per read of a payload | `pkg_kv_parser` |

## Decision

Keep. The delay, with a program which sends the same parts as `pkg.kv` over
loopback in a Linux container (100 requests, median):

| Request | Nagle | `TCP_NODELAY` |
| --- | ---: | ---: |
| `set` with 200 bytes, five parts | 41,296 µs | 22 µs |
| The same bytes in one write | 65 µs | 18 µs |
| `set` with 200,000 bytes, five parts | 154 µs (mean 3,467) | 37 µs (mean 43) |

`pkg.kv` itself on an Apple M1, against a minimal server on loopback. macOS
does not delay the acknowledgement here, so this shows the other two changes.

| Value | `set` before | `set` after | `get` before | `get` after |
| --- | ---: | ---: | ---: | ---: |
| 10 bytes | 42 µs | 28 µs | 41 µs | 28 µs |
| 2,000 bytes | 42 µs | 29 µs | 48 µs | 25 µs |
| 20,000 bytes | 48 µs | 45 µs | 120 µs | 35 µs |
| 200,000 bytes | 92 µs | 82 µs | 836 µs | 85 µs |

`pkg.kv` was not run on Linux for this table.
