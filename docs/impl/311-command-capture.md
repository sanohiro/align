# Bounded command capture trial

**Defer direct pipe reads.** A private release build removed most staging
copies for a full RGB24 frame. Parent CPU time moved little, elapsed time
increased in both exact-frame trials and allocations were unchanged.
Keep the existing fixed scratch in [the process design](std-design/process.md)
and its [Japanese mirror](std-design/ja/process.md).

The shared `run()` and `run_bytes()` drain already owns two independent
exact-size stores. [Rust 1.96](https://github.com/rust-lang/rust/blob/1.96.0/library/std/src/io/mod.rs#L440-L480)
reads into spare capacity and advances by the initialized count. It also
probes for EOF on an exact fit. [Go 1.25](https://github.com/golang/go/blob/go1.25.0/src/bytes/buffer.go#L194-L205)
reads into a buffer's tail and extends its length by the result.

## Implementation closure for the deferred path

The trial retained every 65,536-byte request. Only a bounded stream with
at least one full window remaining supplied its own spare prefix. Smaller
remainders, including zero, and unbounded capture kept the fixed scratch.
Both modes still needed a positive-width EOF probe. Adoption would require
updating the scratch-only read description in both process documents.

The following matrix records the safety conditions for any future trial.
The proposed direct-read tests were deferred with the implementation.

| Boundary | Invariant | Acceptance |
| --- | --- | --- |
| Setup | Preserve the validated limit, two exact L-byte layouts (none for zero), pre-launch shell, nonblocking descriptors and [native launch rules](49-native-process-contract.md). No allocation during bounded drain, wait or transfer. | Existing `command_capture_allocation_bound_and_exact_limit`, `command_capture_zero_is_empty_only`, `command_capture_allocation_failures_abort_before_fork`, `command_capture_descriptor_setup_failures_precede_fork` |
| Destination | Exclusively borrow the first full window of `bytes[len..]` as `MaybeUninit<u8>`. Give the synchronous native read a raw pointer. Never form initialized references over spare bytes, move or grow either store during the call, or retain the pointer. | Proposed `command_capture_direct_read_windows`. Scope a native address and width trace to a child writing one distinct byte per stream. For both streams, check data and EOF destinations at limits 65,535 (both scratch), 65,536 (base then scratch) and 65,537 (base then base + 1). Check every width. |
| Commit | After the syscall check the deadline first. Require a representable positive count no larger than the window before advancing length. The kernel initialized this prefix and the full-window check proves `len + count <= L`. Scratch accepts a whole chunk or rejects it atomically. Retry EINTR, poll again on EAGAIN and close only the EOF descriptor. | Proposed `command_capture_direct_and_scratch_boundaries` for multiple windows plus a tail, independent binary streams, exact EOF, one excess byte on either stream and malformed counts on both destinations. Existing `command_capture_lifecycle_state_matrix` |
| Failure | Preserve stdout-first traversal, timeout precedence, errno mapping, group and child cleanup, descriptor close, reap and null output. A late read cannot advance length. | Raise the 64-byte test bound to a full window for read failpoints in `command_timeout_budget_quantization` and `command_capture_hard_io_errors_are_terminal`. Proposed `command_capture_post_read_timeout_discards_progress` forces expiry after positive native reads on both destinations and checks the private lengths, cleanup and Timeout. |
| Transfer | Expose only initialized `0..len` via `into_vec` with the original global allocation and exact capacity. Preserve binary bytes and validate complete text in stdout then stderr order. Publish only on success. Drop private stores or the published owner once. | Existing `command_run_bytes_preserves_non_utf8_and_nul`, `command_capture_reuse_and_independent_concurrency` |

No type, ABI, cache, generic instance or interface change in whole-program
or per-unit compilation. Move-in, move-out, source nulling, replacement,
return and Drop across branches, loop joins, early exits, `?` and `map_err`
use the same compiler paths. The existing driver owners include
`run_bytes_view_cannot_escape_the_handle` and
`command_run_bytes_matches_whole_program_and_per_unit_abi`.

## Local comparison

The RGB24 capture in align-llm's media decode and video paths sets the
limit to the expected byte count. The align-media video codec uses a
65,536-byte text limit. Compare the release runtime at `ce02e332` and the
trial on Apple M1 with Rust 1.96.1. Time `run_bytes()` with a 30-second
deadline and a child emitting 6,220,800 deterministic bytes (1920 × 1080 × 3)
or one extra byte at that same limit. Outside the timer, check every byte,
empty stderr and successful exit, or Invalid and a null output on overflow.

The release disassembly confirms a single stack destination in the
baseline and a choice of stack or store base plus length in the trial.
Every native read requests 65,536 bytes.

Each row gives medians in milliseconds across five batches of 51
alternating pairs after warmup. The child writes the whole frame in one
request or generates a reusable 64 KiB block with a changing block marker.
Both retry short writes. The block trial reverses library load order.
Parent CPU excludes child execution. Elapsed time includes both processes.

| Child writes | Bytes | Parent CPU before | Parent CPU trial | Elapsed before | Elapsed trial |
| --- | ---: | ---: | ---: | ---: | ---: |
| Whole frame | 6,220,800 | 1.860 | 1.802 | 6.705 | 7.019 |
| Whole frame | 6,220,801 | 1.771 | 1.759 | 6.157 | 6.383 |
| 64 KiB blocks | 6,220,800 | 1.835 | 1.753 | 5.280 | 5.363 |
| 64 KiB blocks | 6,220,801 | 1.698 | 1.645 | 4.860 | 4.950 |

Median paired CPU changes for exact frames were −1.7% and −3.1%.
The unchanged 4 KiB scratch control varied by −3.3% and −1.1%.
A separate Rust global allocator probe with only `PATH=/usr/bin:/bin` in
the environment counted 14 warmed parent allocation calls per run,
including one reallocation, requesting 12,442,366 bytes in total.
Both builds and both frame sizes allocated exactly two 6,220,800-byte
stores. The comparison excludes FFmpeg and downstream copies.
