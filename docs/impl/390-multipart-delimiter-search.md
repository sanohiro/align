# Delimiter search in multipart bodies

`pkg.web.multipart.next` finds the end of a part by looking for the CR of the
next delimiter line. It tested every byte of an upload with two checked reads.

The search now reads eight bytes at a time, finds the lowest CR among them, and
tests the line end and the delimiter only there. The rules for a delimiter and
the returned views are unchanged. The last seven bytes are tested singly.

Align has no operation for the number of trailing zeros. The position of the
lowest mark comes from a multiplication with a table of the eight indices.

| Boundary | Owner |
| --- | --- |
| End of the data and false delimiters at every offset, fillers near CR | `the_delimiter_is_found_at_every_offset` |
| Grammar of parts and delimiters | existing `apps_web_multipart` owners |

## Decision

Keep. Apple M1, release build, one part of 4 MB, smallest of 15 runs.

| Data | Before | After |
| --- | ---: | ---: |
| Random bytes | 2.06 ms | 0.47 ms |
| No CR | 2.00 ms | 0.32 ms |
| Text with CR LF every 60 bytes | 2.26 ms | 0.70 ms |
| 20 bytes | 0.25 µs | 0.21 µs |
