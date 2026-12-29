# HTML builder cost and escaped text

A sweep over the text functions of the runtime compared the time for each
input byte. It includes functions which no consumer uses heavily yet. Three
costs stood out.

## HTML builder

`pkg.template` validated the complete text written so far as UTF-8 on every
`write` and `raw`. The cost of a page was therefore quadratic in its size.

An append admits only complete UTF-8, and a sequence of such inputs is valid
UTF-8. Appends now check only the shell and the new input. `to_string` still
validates the whole payload once before it publishes the string, so a payload
damaged through its raw pointer aborts there. Dropping an unfinished builder
does not read the text. The [builder design](pkg-design/template.md) records
this order.

## Escapes

* HTML, percent and form output share one writer. It copies blocks of 8 bytes
  which need no change, and continues with blocks of 32. In other blocks each
  byte stores a fixed-size table entry and advances by the entry's length, so
  the kind of byte costs no branch. The stored entry is a bounds-checked part
  of the exact destination. Three separate writers and two bounded searches are
  gone.
* The HTML length was a `match` for each byte, which became a table load on
  AArch64. Separate comparisons vectorize.
* Whole HTML, CSV and XML inputs and captured command output use the runtime's
  UTF-8 validator instead of the standard library's.

## ASCII case

`eq_ignore_ascii_case` compared one byte at a time. It now compares 16 bytes,
or two overlapping words for shorter text. The header lookups of HTTP messages
use the same function. The function is part of the bitcode for `--rt-lto`, so it
avoids the iterator adapters which leave an unwinding symbol there.

| Boundary | Owner |
| --- | --- |
| Exact output, exact destinations, too short or long destinations | `encoding_writes_tests`, for all writers, byte values and block boundaries |
| Damaged payload before publication | new `invalid-payload` case of `template_html_malformed_products_abort_before_return` |
| Case folding | `ascii_case_equal_checks_every_byte_at_block_boundaries`, `str_eq_ignore_case_matches_reference` |
| Closed bitcode for `--rt-lto` | `rt_lto` |
| Source behavior | `html_text`, `m10_encoding`, `pkg_template`, `template_ownership`, `pkg_csv`, `std_xml`, `m11_process*`, `m11_http*`, `m12_http_stream`, `http_*` driver suites |

## Decision

Keep all of them. Apple M1, release runtime, one table row or one call through
the runtime ABI including allocation and release, median of 9 batches.

| HTML builder, three appends for each row | Before | After |
| --- | ---: | ---: |
| 10 rows, Japanese, 530 bytes | 4.7 µs | 1.1 µs |
| 100 rows, Japanese, 5,300 bytes | 368 µs | 7.3 µs |
| 1,000 rows, Japanese, 53,000 bytes | 35.9 ms | 0.070 ms |
| 4,000 rows, Japanese, 212,000 bytes | 571 ms | 0.28 ms |
| 1,000 rows, ASCII, 46,000 bytes | 2.47 ms | 0.055 ms |
| 1 row | 0.22 µs | 0.18 µs |

| Call, smaller of two runs | 32 bytes | 4,096 bytes |
| --- | ---: | ---: |
| `html_escape`, plain ASCII | 55 → 29 ns | 3,669 → 428 ns |
| `html_escape`, plain Japanese | 62 → 47 ns | 5,614 → 796 ns |
| `html_escape`, markup | 107 → 55 ns | 8,563 → 2,681 ns |
| `percent_encode`, words and spaces | 55 → 47 ns | 3,779 → 3,086 ns |
| `percent_encode`, Japanese | 74 → 51 ns | 6,519 → 3,442 ns |
| `form_encode`, Japanese | 78 → 53 ns | 7,240 → 3,362 ns |
| `eq_ignore_ascii_case`, equal (16 bytes) | 15.6 → 3.2 ns | 3,199 → 254 ns |

In a separate harness, comparing two texts of equal length which differ in the
first byte takes 1.2 to 1.4 ns longer for 4 to 14 bytes. Clean percent and form
input keeps its earlier path and cost.
