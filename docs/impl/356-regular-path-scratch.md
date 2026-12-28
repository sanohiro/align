# Short regular-file paths

[Rust's small C string adapter](https://github.com/rust-lang/rust/blob/1.90.0/library/std/src/sys/pal/common/small_c_string.rs#L8-L47)
keeps a temporary terminated path on the stack for common sizes.
Use one safe adapter for both ordinary regular-file publishers.
The limit includes the terminator. It places no limit on path length.

## Implementation closure matrix

| Boundary | Invariant and owner |
| --- | --- |
| Admission | Keep the numerical and overlap checks before touching output, then null the output. Reject invalid UTF-8 or embedded NUL before any syscall. Empty input still reaches open. Check both publishers in `regular_reader_abi_preflight`. |
| Scratch | Copy at most 383 bytes to a zeroed stack array and check the exact terminated prefix. Longer paths retain the existing CString path, including NUL rejection before allocating. Neither branch reads past the input or retains it. Exercise 383, 384 and 385 bytes in `regular_reader_native_matrix`. |
| Descriptor and ownership | One synchronous acquisition. Keep the same open flags, EINTR handling, stat, flag restoration, early failure cleanup and handle publication. No changes to descriptor transfer, shell lifetime, Drop, ABI, HIR, MIR, cache, or retained and exclusive path APIs. Keep native controls including FIFO and symlink and `regular_file_positional_lifecycle_and_replay`. |
| Measurement | Compare release archives with isolated allocation counts, full open and close on warmed paths and linked text size. |

## Local comparison

Compare macOS arm64 release archives using both direct runtime entry
points. The timed and allocation-observing binaries each passed 162
controls per version. Observe allocation requests separately, including
the handle on success. For a 48-byte path the reader went from two
requests totaling 97 bytes to one of 48 bytes. The positional file
went from 53 to 4 bytes. A missing path of that length went from
one 49-byte request to none. The savings also held at 383 bytes.
At 384 and 385 bytes allocation counts and sizes stayed unchanged.

Use twelve alternating pairs of 1,200 calls per arm on warmed paths.
Median thread CPU per 48-byte reader open and close went from 11.17
to 11.11 µs. A missing file went from 698 to 664 ns for the reader
and 696 to 663 ns for the positional file. The main gain is the
removed allocation. The linked probe lost 248 bytes of text.
