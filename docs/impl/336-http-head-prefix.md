# Incremental HTTP/1 line validation

The response decoder already looks for LF in new input only. Its
incomplete-line path still checks all accumulated bytes on every
read. [picohttpparser](https://github.com/h2o/picohttpparser/blob/dd573d8fa9264c646a400e96ce9f07dea6f156e4/picohttpparser.c#L192-L217)
resumes a delimiter search near the previous end.
[http-parser](https://github.com/nodejs/http-parser/blob/v2.9.4/http_parser.c#L1388-L1433)
tracks the current header value state. Use these cursor ideas with
Align's existing [HTTP grammar](std-design/http.md). Both the bounded
LLM provider and streaming model downloader receive HTTP/1 heads.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Consumption | Let eager feed use the head-only loop and continue its own state machine on residual bytes. A final head ends head-only consumption, not necessarily the body. Interim heads reset all per-head/line state while retaining cumulative bytes. Preserve the exact head limit before syntax beyond it and the no-more-input decision at equality. Check `http_head_guard_is_exact_across_informational_heads` and stream and chunked owners. |
| Incomplete line | Keep the previous line length across append, never a pointer. A pending CR requires LF. Preserve fixed status prefix checks through byte 13. Check only appended reason bytes after that. A single bit tracks crossing the first colon of an unfinished header. Accept a colon beginning a refill only after a nonempty name. Validate name and value fragments with the existing token and response byte rules. Reset on every completed line. No bare LF, interior CR or folding. |
| Completion | CR without LF still checks full line syntax immediately, including incomplete status, status 000 and missing header colon. Final LF owns count, decimal and framing checks as before. Retain whole-head verification and body selection. Reject on the same feed before any additional read. Check per-prefix and split tests for both entrypoints alongside `http_decoder_rejects_recognizable_prefix_errors_immediately` and `http_response_head_strict_validation_matrix`. |
| Scope | No new unsafe operations, allocation, stored references, wire grammar, ownership transfers, publication, retries, connection or pooling decisions. Error precedence, cleanup, return, branch/loop joins, generics, interfaces, ABI and lowering stay unchanged. Check `http_chunked_client`, `http_read_stream` and `m11_http_bounded`. |
| Cost | Exercise partial-line validation over a long fragmented reason, name and value and bound work by the bytes received. Compare release parser thread CPU under whole and split feeds, including interim responses, small ordinary and many-line controls. Keep allocation growth, consumption and final state checks independent of timing. |

## Local evidence

Kept the shared loop. `http_response_prefix_rejects_on_exact_byte_across_refills`
checks each possible initial cut followed by bytewise feeds through the
first invalid byte. `http_response_prefix_preserves_exact_header_budget`
covers the limit at an unfinished line, a completed field and the final
blank line. `http_response_prefix_scan_is_linear_across_growth_and_interim_heads`
counts the actual slices presented for partial validation, including
rechecking a whole line at CR. Each head can revisit at most 78 bytes
while recognizing the fixed status prefix.

On arm64 macOS, compare a0406e8c and the changed release test binary
with allocation counting, including the test-only scan counter on the
changed side. The same local probe used 12 alternating pairs per cell.
Median thread CPU time per response head in microseconds follows.
Cases with long fields use a 32,750-byte run.

| Feed and case | Bytes per refill | Before | After |
| --- | --- | ---: | ---: |
| Eager reason | 64 | 6782.90 | 85.52 |
| Eager name | 64 | 9052.35 | 114.15 |
| Eager value | 64 | 6778.44 | 85.42 |
| Streaming value | 64 | 6744.48 | 84.03 |
| Eager value | Whole | 53.68 | 53.74 |
| Eager 128 fields | Whole | 8.81 | 7.94 |
| Eager ordinary | Whole | 0.215 | 0.209 |
| Streaming ordinary | Whole | 0.286 | 0.287 |

All 60 cells agreed on allocations, bytes, growth, consumption, spans
and framing. The largest slowdown by median paired ratio was 1.85%
on an eager reason split at 32 KiB. These are parser costs only.
