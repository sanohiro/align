# std services: RAM, network, HTTP, processes, compression, crypto

> 🌐 **English** · [Japanese](./ja/18-std-services.md)

This chapter covers RAM observation, networking, HTTP, processes, compression, and cryptography. The same boundary rules apply: imports name capabilities, operating-system and engine failures return `Result`, and sockets, children, clients, responses, and streams that own resources are Move values.

## `std.os`: observe RAM

The two Impure nullary queries return ordinary `Result<i64, Error>` byte counts:

```align
import std.os

fn main() -> Result<(), Error> {
    total := os.physical_memory()?
    available := os.available_memory()?
    print(total)
    print(available)
    return Ok(())
}
```

Linux/WSL2 reports its current kernel/VM's MemTotal and MemAvailable. macOS
reports hw.memsize and Align's `(free_count + inactive_count) * host_page_size`
advisory estimate. Calls allocate no Align/Rust heap storage, retain no native
resource and sample independently. These values neither reserve RAM nor report
VRAM; container/address-space limits can be lower. Keep application caps and
allocation checks. See the exact [std.os contract](../impl/std-design/os.md).

## `std.net`

`std.net` provides DNS, TCP, UDP and Unix streams. A TCP or Unix connection owns its file descriptor. Its `reader()` and `writer()` borrow that connection and reuse the I/O vocabulary from chapter [13](13-std-os.md).

```align
import std.net

pub fn main() -> Result<(), Error> {
    ips := dns.resolve("example.com")?
    print(ips.len())
    return Ok(())
}
```

The main surface is `tcp.connect`, `tcp.listen`/`accept`, `udp.bind`/`send_to`/`recv_from`, and `dns.resolve`. Network operations are impure and therefore cannot appear in `par_map`. Bind owning handles before taking a reader, writer, or another method view; the compiler prevents a borrowed stream from outliving its connection.

For two processes on one machine, start the server with `listener := unix.listen(path)?`.
The client calls `client := unix.connect(path)?`, and the server accepts with
`server := listener.accept()?`. Both connections support `reader()` and `writer()`.
Closing the listener leaves the socket name in place. Choose a directory you
control and call `fs.remove(path)?` after the final accept.
See the [working exchange](../impl/std-design/net.md#filesystem-unix-domain-sockets).

## `std.http`

Use `std.http` when the data is HTTP rather than an unstructured byte stream. The client owns a keepalive pool, supports verified `https://` through the system trust store, and returns a Move response whose headers and body are zero-copy views.

```align
import std.cli
import std.http

pub fn main(args: array<str>) -> Result<(), Error> {
    c := cli.command("get")
    c.flag_str("url", "https://example.com/")
    p := c.parse(args)?

    cl := http.client()
    resp := cl.get(p.get_str("url"))?
    print(resp.status())
    print(resp.body().len())
    return Ok(())
}
```

HTTP status is data: a 404 is a successful HTTP response, not an `Err`. Transport, TLS, and malformed-message failures are errors. `cl.get_many(urls, degree)` performs bounded blocking-I/O overlap while preserving input order. Server primitives are deliberately below framework level: `http.serve`, `accept`, request views, `http.response`, and `respond`. For SSE or another streaming body, `respond_stream` yields an `http_stream` while the request context stays readable (borrowed, spent); call `send` for each chunk and `finish` for the sole clean terminator — or, before the first `send`, `reject(rb)` to answer with a normal error response instead.

### Require HTTP/2

Use `req := http.request("GET", url)` and `resp := cl.request_http2(req)?`
when the endpoint requires HTTP/2. The [runnable example](../../examples/http2_client.align)
takes `--url` and prints the final status and body size. It requires verified
HTTPS with ALPN `h2` and never falls back to HTTP/1.1.

To stream responses on one connection, pass two URLs from the same HTTPS
origin to the [multiplexing example](../../examples/http2_streams.align)
with `--url` and `--second`. It queues both requests before reading. Each
`streams.next(out)?` returns the stream ID and overwrites the same 8 KiB
buffer. Process the bytes before the next call. An empty buffer marks either
a final head or, when `streams.ended()` is true, completion of that response.
ID zero marks completion of the entire set. The example prints each completed
ID and status, followed by both byte counts in request order.
See the [HTTP/2 contract](../impl/std-design/http.md#http2) for limits and errors.

### Keep the listener owned and capture a request view

The listener returned by `http.serve` has the Move type `http_server`. A helper
can borrow it for `accept`, while the caller keeps ownership. `ctx.view()` gives
a Copy `http_request_view` for reading the request or capturing it in a callback:

```align
import std.http

fn receive(borrow server: http_server) -> Result<http_request_ctx, Error> = server.accept()
fn checkpoint(read: fn() -> Result<bool, Error>) -> Result<bool, Error> = read()

fn main() -> Result<(), Error> {
    server := http.serve("127.0.0.1", 8080)?
    ctx := receive(server)?
    request := ctx.view()
    print(request.path())
    print(checkpoint(fn { request.peer_eof() })?)
    return ctx.respond(http.response(200))
}
```

This program accepts one request, prints its path and the EOF observation, and
sends an empty 200 response. The callback captures the view, leaving `ctx`
available to respond after the last view use. Creating the view allocates no
storage and copies no request bytes. It supports `method`, `path`, `body`,
`headers`, `upgrade_ready`, and `peer_eof`; it cannot send a response or own the
connection.

`peer_eof()` makes one nonblocking, nonconsuming observation. `true` includes a
peer that closed only its sending half, which may still expect a response;
`false` does not guarantee the peer is alive. The application decides whether
an observation should cancel work. The example propagates observation errors
with `?` and responds regardless of the Boolean result.

A request view must not outlive its context. If a spawned task captures it,
join that task before responding or starting a response/upgrade stream.
See [the HTTP contract](../impl/std-design/http.md) for the full lifetime and
response rules.

### Receive binary bodies without retaining the whole response

The runnable [http_fetch example](../../examples/http_fetch.align) composes
`std.cli`, `std.http` and `std.io`. Build it from the repository root:

```bash
./target/debug/alignc build examples/http_fetch.align
./http_fetch --url http://127.0.0.1:8082/v1/jobs/EPOCH/ID/artifacts/mux > scene.mp4
```

Replace the URL with your endpoint. The [multimodal reference](27-multimodal-reference.md)
supplies that artifact route after a job completes. Only a zero exit status means
the body was complete and every stdout write succeeded; an error may leave a
partial file. Redirecting stdout does not publish a file atomically.

The example accepts only final status 200 and preserves all body bytes. It uses
one 64 KiB buffer and one unbuffered stdout writer, bound before the loop:
`stream.read(out)` overwrites the buffer, and `output.write(out.bytes())`
consumes its borrowed byte view before the next read. A zero count means
completion. Chunk framing is removed by the stream;
the application performs no UTF-8 conversion or whole-body accumulation.
`buffer.try_new(65536)?` propagates an allocation error before the first read.

`--max-body-bytes` defaults to 64 MiB and accepts 1..1073741824 decoded bytes.
`--timeout-ns` defaults to 30 seconds and must be positive. Both limits are
validated before network I/O. The HTTP timeout applies independently to each
connect, send and transport receive; it does not bound DNS, stdout writes or
the total download. A peer making progress can take longer than one timeout.
Use `--help` separately to print usage; help writes also propagate stdout errors. Empty URL, invalid limits and non-200
status return `Error.Invalid`; exceeding the body cap is `Error.Code(-1)`. Transport,
framing, timeout and output errors propagate through `?`.

### Read SSE progress through a bounded client

The runnable [http_sse_watch example](../../examples/http_sse_watch.align)
prints SSE data fields as they arrive through the existing receiver:

```bash
./target/debug/alignc build examples/http_sse_watch.align
./http_sse_watch --url http://127.0.0.1:8081/v1/jobs/EPOCH/ID/events --max-events 32
```

Use your job's epoch/id and observer port from the
[multimodal reference](27-multimodal-reference.md), or another SSE endpoint.
The example asks for `text/event-stream` and, after request admission, accepts
only status 200. It does not validate the response content type or decode an
application schema. Each dispatched event contributes its data text followed
by one LF; multiline data stays multiline, and an empty-data event prints a
blank line. Event names, IDs and retry values are omitted. The output is data
text, rather than a JSONL or event-record format.

`--max-events` defaults to 1024 and accepts 1..1048576. Reaching that count is
successful bounded observation: the stream closes immediately, even if the peer
is still sending. Clean stream EOF also succeeds; comments and control-only
blocks do not count, and the existing SSE parser discards an incomplete final
block. There is no automatic reconnect or retry.

`--event-bytes` defaults to 65536 and accepts 1..1048576. One explicit buffer is
reused for every event. Its capacity bounds the combined event name, data and
last ID, including fields omitted from stdout. `buffer.try_new(event_bytes)?`
propagates an allocation error before connecting. Event views are written before
the next `next(out)` invalidates them; nothing accumulates the full event history.

`--max-body-bytes` defaults to 67108864 and accepts 1..1073741824 decoded bytes,
including comments and control fields. `--timeout-ns` defaults to 30000000000
and must be positive; configure a longer interval for a quiet producer. The
existing timeout bounds individual connect/send/transport-receive operations,
not DNS, stdout writes or total watch duration. CLI limits are validated before
network I/O, and `--help` reports usage separately through checked stdout writes. Output-window and body-cap
refusals remain Code(-1); SSE source-work overflow is Invalid, with the body cap
taking precedence at the same source boundary. Other transport, parser, timeout
and output errors propagate. A late failure may leave a stdout prefix.

## `std.shm`

To share a small message across two processes, run
[shared_memory.align](../../examples/shared_memory.align) from the repository root.

```bash
alignc build examples/shared_memory.align
./shared_memory demo-$$
```

The parent creates a four-byte region, writes `ping` at generation 0 and
starts the same executable as a child. The child opens the name and checks
the four mapped bytes with `inspect`. It passes the observed generation
to `edit` and changes just the vowel in place. If a peer has already
published another message, the edit fails before calling the action.
The parent copies the reply with `read_into` and prints `pong` at generation 2.

The parent calls `unlink` even when the exchange returns an error. Drop only
detaches. If a process dies during a copy or action, the region can stay busy. Open it
for cleanup, unlink it and create a new one. See the [name, size and recovery
rules](../impl/std-design/shm.md) before sharing data between applications.

## `std.process`

```align
import std.process

pub fn main(args: array<str>) -> Result<(), Error> {
    if args.len() < 2 { return Err(Error.Invalid) }
    ch := process.spawn(args[1], args[1..])?
    result := ch.wait()?
    match result.termination {
        Exited(code) => {
            print("exited")
            print(code)
        }
        Signaled(signal) => {
            print("signaled")
            print(signal)
        }
    }
    return Ok(())
}
```

The argv slice includes `argv[0]`. `wait()` returns the Copy record `process.wait_result`: `termination` distinguishes `Exited(code)` from `Signaled(signal)`. A child's nonzero exit is result data, not an I/O error. This example prints the kind and value, then returns `Ok(())`; it does not forward the child's exit code. `max_rss_bytes: Option<i64>` carries the child's native maximum resident memory observation in bytes when available.

For live binary output, see [`examples/process_output.align`](../../examples/process_output.align). Build it with `alignc build examples/process_output.align`, then run `./process_output /usr/bin/printf 'align\n'`, or pass another executable and its arguments. `command.start()` uses `/dev/null` for stdin and captures both output pipes. The example drains both through one explicitly initialized 64KiB writable array and writes each received prefix to the corresponding output without text decoding. `Some(n)` supplies bytes, `Some(0)` marks EOF, and `None` means pending or interrupted; both pipes must reach EOF before the final `wait()`. It maps nonzero exits and signals to `Error.Invalid`, rather than forwarding the child status.

Each `poll` waits at most one second; this is not a whole-command deadline. Output writes, final wait and child Drop may block. A read or write error can leave an already-written prefix, and this example does not forward stdin or cap output.

A `child` is a Move handle and Drop reaps an unwaited direct child, so it cannot silently become a zombie. Drop may block and does not certify descendant termination. `process.exec` replaces the image and runs no cleanup on success. `process.exit` performs the current cleanup path first; `process.abort` is the explicit immediate `_exit` path and skips cleanup.

## `std.compress` and `std.crypto`

Compression owns its output buffer and borrows the tuned system engines:

```align
import std.compress

pub fn main() -> Result<(), Error> {
    zipped := compress.gzip_compress("align", 6)?
    plain := compress.gzip_decompress(zipped.bytes(), 1024)?
    print(plain.len())    // 5
    return Ok(())
}
```

`gzip_*`, `zstd_*`, `zlib_*` and `deflate_raw_*` all borrow their input and return
an independent owned buffer. Choose the framing required by the file or protocol:
zlib adds its header and checksum, while raw DEFLATE has neither. Decoders require
complete input and reject trailing junk. gzip and zstd accept concatenated
members/frames; zlib and raw DEFLATE accept exactly one stream.

Every decoder accepts a trailing output-byte limit, as the 1024-byte limit above.
Omitting it selects 1 GiB. The limit must be between zero and 1 GiB inclusive;
an out-of-range limit aborts before decoding. Corrupt input or output exceeding
the limit returns an error without a partial buffer. Exact fits succeed. The
limit bounds decoded payload storage, not the native engine's workspace,
allocator overhead or total process memory. See the
[compression contract](../impl/std-design/compress.md) for framing and error details.

`compress.crc32(data)` is the checksum which gzip, PNG and ZIP files carry, as a `u32`. For data in parts pass the checksum so far:
`compress.crc32(second, compress.crc32(first))`. It finds accidental damage; against intent use `std.crypto`.

`std.crypto` provides OS random bytes, SHA-256/512, HMAC-SHA256, HKDF-SHA256, Argon2id, AES-256-GCM, ChaCha20-Poly1305, and constant-time equality through OpenSSL. Argon2id requires the provider added in OpenSSL 3.2; on an older engine that operation returns `Error.Code` without producing output. AEAD open is all-or-nothing: authentication failure releases no plaintext. `constant_time_equal` is constant-time over equal-length contents; input length is public. `crypto.blake3(data)` returns an independently owned 32-byte digest through the official BLAKE3 C library.

### Hash a file incrementally

For a large artifact, feed a reused byte buffer into `crypto.sha256_stream()`
instead of retaining the whole file. This program hashes `artifact.bin`:

```align
import std.crypto
import std.encoding
import std.fs

fn sha256_reader(input: reader) -> Result<string, Error> {
    digest := crypto.sha256_stream()
    mut chunk := buffer.try_new(65536)?
    loop {
        n := input.read(chunk)?
        if n == 0 { break }
        digest.update(chunk.bytes())
    }
    result := digest.finish()
    return Ok(encoding.hex_encode(result[..]))
}

pub fn main() -> Result<(), Error> {
    input := fs.open("artifact.bin")?
    print(sha256_reader(input)?)
    return Ok(())
}
```

Each read replaces the buffer's initialized bytes. Update borrows those bytes
only for the call; the next read can reuse the same storage. Input is binary,
so NUL and non-UTF-8 bytes need no conversion. `finish()` consumes the digest
and produces an owned 32-byte result; hex encoding produces an owned string.
The fallible buffer constructor propagates an allocation error before reading,
so it cannot produce a digest by mistaking an unavailable window for EOF.
`?` propagates allocation/file/read errors and ordinary Drop releases the reader
and any unfinished digest. A digest describes the bytes actually read, rather than
certifying a stable filesystem snapshot. See the
[incremental SHA-256 contract](../impl/std-design/crypto.md#incremental-sha-256)
for the ownership and provider-failure rules.

The runnable [file_sha256 example](../../examples/file_sha256.align) adds CLI
selection, an input byte cap and checked stdout writes:

```bash
./target/debug/alignc build examples/file_sha256.align
./file_sha256 --file scene.mp4 --max-input-bytes 4294967296
./file_sha256 < scene.mp4
```

An omitted or empty `--file` reads stdin. `--max-input-bytes` defaults to 1 GiB
and accepts 0..2305843009213693951; zero admits only empty input. Parsing and cap
validation precede opening a file or reading stdin. Use `--help` for usage;
help writes also propagate stdout errors.
The example reuses one 64 KiB window and emits one lowercase 64-character digest
plus newline only after EOF. A cap violation returns `Error.Code(-1)` before
updating the digest, but the read may already have consumed one window past the
cap. Input errors emit no digest. A stdout error propagates and may leave a
digest prefix; the byte cap does not bound blocking input time. Existing crypto
provider/allocation failures remain hard errors as specified above.

## `std.log`

A logger owns the writer you give it and uses an explicit minimum level. This program writes `[INFO] ready` to stderr and suppresses the debug record:

```align
import std.io
import std.log

fn main() -> Result<(), Error> {
    logger := log.new(io.stderr.buffered(), log.level.Info)
    logger.line(log.level.Info, "ready")
    logger.line(log.level.Debug, "details")
    return logger.flush()
}
```

`log.new` consumes the writer; use the logger from then on. The levels are `Debug`, `Info`, `Warn`, `Error`, and `Off`. `line` accepts text or a builder and returns Unit. It records the first output failure internally and suppresses later writes; `flush()` reports that failure through `Result`. Call it explicitly when losing log output should affect your program's result.

Arguments are evaluated even for a disabled level. Use `if logger.enabled(log.level.Debug) { ... }` around expensive message construction. The logger escapes line breaks so each record occupies one line. It does not add timestamps, structured fields, or a global logger; use ordinary templates or builders for message text. See the [logging design](../impl/std-design/log.md) for the exact format and ownership rules.

## High-throughput building blocks

Three other tools support streaming and larger programs:

- `fs.create_rw` / `fs.open_rw` with `pread`, `pwrite`, and `len` for offset-addressed files.
- `array_builder<T>` with `push`, `append`, nonconsuming `len()`, and consuming `build()` for a result whose final length is discovered while reading.
- buffered `read_line` and arena checkpoint/reset for streaming workloads, plus HTTP response streaming described above.

Read an already-appended independent Copy value with `b[i]`. The value remains
usable after growth or `build()`. The index must be inside the initialized length;
reserved capacity is not data. Strings, views and owning elements cannot be read
this way before build. Keep the builder unchanged while evaluating the index.

```align
fn main() {
  mut spans: array_builder<i64> := array_builder(1)
  spans.push(7)
  first := spans[0]
  spans.push(9)
  values := spans.build()
  print(first)
  print(values[1])
}
```

Choose the narrowest layer that names the work: `reader`/`writer` for bytes, `std.net` for sockets, `std.http` for HTTP, and `pkg` for routing, middleware, protocols, and frameworks. The first-party `pkg.web`, `pkg.frame`, and `pkg.auth` packages now provide concrete examples; chapter [23](23-packages.md) introduces them.
