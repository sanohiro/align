# Ordinary data paths and compiler token traffic

Compare the existing operations against release sources at `6099ba2a`.
Public types, byte formats, error precedence, operation order, target
selection and allocation ownership stay fixed.

## Implementation closure matrix

| Owner | Change and invariants | Verification |
| --- | --- | --- |
| [JSON documents](238-json-document-render-options.md) | Copy validated literal runs up to the remaining output budget. Decode each escape once. Preserve sticky failure, malformed control rejection, keys, exact caps, nesting and raw tokens. No decoded allocation. | `json_doc_encode` and runtime differential boundary tests |
| [Unicode NFC](191-unicode-nfc.md) | After input admission and extent checks, a whole ASCII string needs only the ordinary owned output. Keep empty handling, fallible output acquisition, zero on error and general scratch for mixed input. | `unicode_nfc` owners including allocation failures and normalization corpus |
| Arena | Preserve the ordinary bump cursor across large spills. Only the owning chunk list moves. Keep absolute alignment, overflow checks, exact zeroing and uninitialized suffix rules. Never reissue live bytes. Reset and end still release all chunks and mappings. | `arena_alloc_is_stable_across_chunks`, `arena_allocation_classes_initialize_only_by_contract`, alternating-spill and reset coverage |
| [Frame](pkg-design/frame.md) | Reject string candidates by high hash bits in existing links. Capacity bounds every ordinal. Check the sentinel before decoding, then confirm potential hits by byte equality. Keep count and fill consistent, limits, stable order, zero output and the integer control. | `frame_hash_chain_collision_and_capacity_boundaries_are_exact`, `frame_string_join_is_byte_exact_for_nul_newline_utf8_and_prefixes`, `pkg_frame` |
| WebSocket | Mask complete words then handle remaining bytes. Preserve exact reads, frame-relative position, append order, partial errors and control frames. No padding assumption. | `apps_ws`, `apps_ws_close` and boundary payload oracles |
| [Sort](300-sort-reuse.md) | For the existing total-order precheck, reverse an exclusively owned output only after proving full strict descent. Preserve stable ties, zero and singleton cases, original key evaluation order and count, donation eligibility and key cleanup. Exclude floating-point and user comparators. | `sort_adaptive`, `sort_records::key_record_lifetimes_and_cleanup`, `sort_by_key`, `sort_comparator` |
| Parser and formatter | Reuse token storage and compare borrowed significant text. Keep spans, recovery, output re-lex and re-parse, semicolons and float normalization. Shared tokens stay readable. Consumed payloads cannot be needed by lookbehind. | `align_parser` and `align_fmt` unit tests, valid and malformed source comparisons |

No new MIR operation, parameter mode, escape, move, source nulling,
replacement, Drop, return path or ABI. Existing cleanup covers branches,
joins, loops, `match`, `else`, `?`, `map_err` and early exits. Whole-program,
imported and generic callers use the same checked types and lowering.
The cache continues to identify the compiler and runtime by content.

One matched release pair tests the full set. Arena, text and join consumers
share the same runtime archive. Separating the compiler from the emitted
programs would require rebuilding both sides of the same comparisons.

## Source comparisons

* [yyjson](https://github.com/ibireme/yyjson/blob/0.12.0/src/yyjson.c#L8609-L8658)
  separates ordinary text from escape processing. Use Align's existing
  special-byte scanner on a window bounded by remaining builder space.
  A short output limit must still admit a complete shrinking escape.
* [ICU4X](https://github.com/unicode-org/icu4x/blob/bf913b202f566e4882e3b94e42121978779ea0b2/components/normalizer/src/lib.rs#L1584-L1606)
  checks whether composition is needed. Align bypasses decomposition only
  for a whole ASCII input. A combining mark can change the last ASCII starter.
* [LevelDB](https://github.com/google/leveldb/blob/1.23/util/arena.cc#L20-L35)
  preserves its active block across a large allocation. Align swaps the
  owning handles after a spill of at least 64 KiB. The ordinary chunk and
  offset remain current, with original absolute alignment and zeroing rules.
* [DuckDB](https://github.com/duckdb/duckdb/blob/v1.4.0/src/execution/aggregate_hashtable.cpp#L609-L640)
  checks hash bits before loading the full key. For a nonempty Align join,
  the index budget and power-of-two capacity imply `R < C <= 2^58`.
  Each incoming link can store six tag bits above the row number.
  The all-ones sentinel is outside that domain. Tails stay untagged.
* [µWebSockets](https://github.com/uNetworking/uWebSockets/blob/v20.74.0/src/WebSocketProtocol.h#L288-L340)
  repeats a four-byte mask across a word. Align reads and writes only
  complete words in the exact slice. A full scratch read consumes 32,768
  bytes, so each subsequent chunk starts at the same mask position.
* [Rust driftsort](https://github.com/rust-lang/rust/blob/1.85.0/library/core/src/slice/sort/stable/drift.rs#L225-L247)
  recognizes descending runs. Align tests the first pair once and
  continues only in that direction. A tie breaks strict descent. A
  successful reversal swaps collected values after the last comparison,
  leaving key storage in place for the normal cleanup.
* [Ruff](https://github.com/astral-sh/ruff/blob/a9021780829f902e04e3ab0f1991c66e1f09c220/crates/ruff_python_formatter/src/lib.rs#L142-L159)
  retains tokens for formatting. [Oxc](https://github.com/oxc-project/oxc/blob/crates_v0.159.0/crates/oxc_parser/src/lexer/identifier.rs#L43-L87)
  avoids eager identifier copies. Align keeps its owned AST. Ordinary
  parsing transfers strings out of consumed tokens. Formatting borrows the
  token vector, compares significant source slices and reparses the output.

## Local measurements

Apple M1, Rust 1.96.1 and LLVM 22. These are workload comparisons against
`6099ba2a`. They are neither regression thresholds nor end-to-end predictions.

### Compiler

Median thread CPU time over 24 alternating passes, optimized Rust with
mimalloc, files preloaded, destruction included. Allocation and reallocation
calls were counted separately. Other builds ran concurrently.

| Workload | Before (ms) | After (ms) | Calls before | Calls after |
| --- | ---: | ---: | ---: | ---: |
| Format 37 app sources | 43.008 | 32.134 | 772,009 | 391,988 |
| Lex and parse the same apps | 13.249 | 11.445 | 184,539 | 133,336 |
| Format 99 examples | 8.396 | 5.996 | 159,459 | 78,122 |
| Lex and parse the same examples | 2.230 | 1.983 | 36,565 | 26,723 |

Formatting, AST dumps and diagnostics matched across these 136 files
and 267 input prefixes including templates, Unicode and incomplete syntax.
The app corpus predates the WebSocket change. With a fresh process on
each of 18 alternating runs and the Align cache off, formatting
`apps/db/pkg/db.align` used 53.4 vs 50.0 ms of process CPU time. Checking
1,001 small functions took 228.6 vs 228.8 ms wall time. These noisier
CLI results provide no evidence of a whole-build speedup.

### Arena

Alternate 256 and 65,536 bytes 64 times at alignment 8. The old policy
requested 128 chunks (8,389,120 backing bytes). Reusing the current
chunk requests 65 (4,260,352 bytes). These counts follow from the
chunk capacities and exclude headers, allocator rounding and resident
memory. The regression test also exercises 64-byte alignment, mixed
initialization, previous writes and reset.

### Generated sort

Export `fn sorted(xs: slice<u64>) -> array<u64> = xs.sort()` with
`emit-obj --target-cpu baseline`. Link both objects against the same
baseline release runtime. Compare the input and output at 22 lengths
from zero through 65,536. The table uses the largest length. Times
include the call through ctypes and freeing the returned array.
Each number is the median of three runs of 31 alternating thread CPU
samples after four warmups.

| Order | Before (µs) | After (µs) |
| --- | ---: | ---: |
| Ascending | 50.42 | 42.46 |
| Strictly descending | 808.25 | 58.04 |
| Shuffled | 4,012.25 | 4,049.50 |
| Shuffled, 16 keys | 1,737.96 | 1,767.54 |
| Descending except for a final tie | 827.46 | 894.58 |

A counting allocator recorded two 524,288-byte buffers before and one
after for strict descent. The generated text grew from 968 to 1,052
bytes. A last-pair tie costs a complete scan followed by the ordinary
stable sort. No heuristic treats that case as reversible. Selecting
the direction outside the loop avoids rechecking it on ascending input.

### Text and WebSocket payloads

Median of three runs of 16 alternating thread CPU batches. The runtime
probes load both release libraries. For JSON, parse one root string
before timing, then create the builder, re-escape to the exact output
cap, finish, check all bytes and free. NFC includes output verification
and release. Two batches warm each runtime before measurement.

| Input | Before (µs) | After (µs) |
| --- | ---: | ---: |
| JSON, 4,096 literal ASCII bytes | 10.543 | 0.431 |
| JSON, 64 repeats of 62 literal bytes and an escaped newline | 10.229 | 2.094 |
| JSON, 2,048 escaped newlines | 6.412 | 1.743 |
| JSON, 1,024 escaped ASCII code points | 8.123 | 7.119 |
| JSON, 512 escaped surrogate pairs | 6.168 | 6.338 |
| JSON, 65,536 literal bytes under an eight-byte cap | 0.042 | 0.040 |
| JSON, 4,096 literal bytes with re-escaping disabled | 0.231 | 0.232 |
| NFC, 4,096 ASCII bytes | 220.893 | 0.542 |
| NFC, 512 repeats of 日本語 | 90.216 | 91.121 |
| NFC, 1,365 decomposed acute accents with their starters | 170.829 | 171.221 |

For WebSocket data, compile the old offset loop and the new chunk
helper together at baseline CPU. Check bytes and neighboring guards at
all eight alignments for lengths 0–256 and 32,759–32,768. Time at phase
zero on a one-byte-offset slice after one warmup. At seven bytes the
loop took 7.78 vs 8.01 ns, at 125 bytes 137.30 vs 13.16 ns and at
32 KiB 36.07 vs 2.25 µs. The bodies occupy 92 and 216 bytes by adjacent
symbol offsets. The optimized XOR is a scalar 64-bit operation. Socket
I/O, framing and appending are outside these timings.

### Frame joins

Use the [join workloads](../../bench/frame_join/src/main.rs) with
separate columns, the exact pair cap and both release libraries in
one process. Verify every returned ordinal pair during warmup. Time
the native call through ctypes, excluding the later verification and
free. Report the median of three runs of 26 alternating thread CPU
samples after two warmups.

| Input | Before (ms) | After (ms) |
| --- | ---: | ---: |
| 80,000 matching strings per side | 7.567 | 5.894 |
| 128 by 512 strings in one bucket | 0.583 | 0.252 |
| 200,000 integers per side | 6.971 | 6.989 |
| 100,000 by 20,000 integers, duplicate fanout | 1.585 | 1.629 |

The unchanged integer index keeps the signed ordinal check. String
links use sentinel equality and the original three index arrays.
These measurements cover this machine and corpus only.
