# Align v0.14.0 Release Notes

Align v0.14.0 lets a structured task take ownership of an open file, streams compression between readers and writers, and adds HTTPS clients with per-origin trust settings. It also expands typed JSON support and reduces command-line parsing work.

## Upgrading from v0.13.0

- UDP `recv_from` now returns `Result<net.datagram, Error>`. Replace a byte-count binding with `packet := socket.recv_from(buf)?` and read `packet.n`. The sender is available as `packet.peer.host` and `packet.peer.port`. Supply a buffer with nonzero capacity, even to receive an empty datagram.
- Rename user-defined types named `bitset`, including in imported modules. The compiler reserves this name for the built-in packed bit view.
- `fs.read_file` preserves specific I/O errors. Code that matches only `NotFound` should also handle other failures such as permission denial.
- Source builds now require the libblake3 header and library. Prebuilt packages include the static provider. Install `alignc`, `align-repl`, `libalign_runtime.a`, `libblake3.a` and the matching cache together, then rebuild generated programs.

## Ownership and data processing

- A function literal passed directly to `spawn` can move eligible owned values, including files, into a worker. The worker can return the file through the task result. Ordinary stored functions retain Copy-only captures.
- `make().field` and `read()?.field` can move a complete owned field out of a returned record. The compiler cleans up the remaining fields.
- `text.find_any(chars)` reports the first matching Unicode scalar's UTF-8 byte offset. `text.split(separator)` keeps empty fields and borrows the input bytes.
- `json.decode` accepts `array<str>` as a root target. Unescaped strings borrow the input and escaped strings require an active arena. `json.encode(rows[i])` and `json.encode_bounded(rows[i], limit)` accept whole records from named arrays and slices without consuming the element.
- `core.bitset` provides borrowed packed bits, including unaligned windows. Vector `select` can broadcast one scalar operand. A bound `soa<R>` can compute several grouped aggregates in one scan.

## Networking and binary data

- `tcp.listen` and `udp.bind` accept port zero. Use `local_addr()` to retrieve the endpoint assigned by the operating system.
- `http.tls_client` scopes trust roots, client identity and certificate revocation lists to one HTTPS origin. Session resumption is off by default. Enabling it requires explicit trust roots and an empty revocation list.
- `std.compress` streams gzip, zlib, raw DEFLATE and Zstandard through borrowed readers and writers. Preset dictionaries are available for zlib, raw DEFLATE and Zstandard.
- `crypto.blake3(data)` returns an independent 32-byte unkeyed digest.

## Compiler and runtime

- The lexer skips each comment and blank line once and copies uninterrupted string literal text in runs. The runtime processes decimal digits in groups and avoids repeated work in delimiter search, literal splitting, JSON string decoding and bitset predicates.
- Borrowed element calls and indexed record field reads use a single unsigned bounds comparison where the compiler proves a nonnegative length. Out-of-bounds errors retain the signed index and length.
- On Apple M1, a command with 21 registered flags and 12 explicit options took about 30% less time to parse and 12–15% less time across argument admission, registration, parsing, getters and cleanup. Two-flag timings varied by a few percent. Launch-to-exit measurements showed no consistent process-level speedup.

Native archives target Linux x86_64, Linux ARM64 and macOS Apple Silicon. Debian packages and a Homebrew formula accompany the archives.

[Full changes since v0.13.0](https://github.com/sanohiro/align/compare/v0.13.0...v0.14.0)
