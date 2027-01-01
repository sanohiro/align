# First growth of a builder

`builder_write_str_int_str`, `builder_write_pair` and their tests are gone since [plan 483](483-short-texts-in-the-program.md).

A text builder starts without storage, reserved at least 8 bytes on its first
write and doubled from there. A short text written in pieces, such as a header
line or a query field, then passed through 8, 16 and 32 bytes with a
reallocation at each step. On macOS and glibc an 8-byte request takes at least 16
bytes anyway.

The first growth now reserves at least 32 bytes. A larger first write still gets
exactly its length, later growth still doubles, a requested capacity is kept,
and a byte limit still bounds every growth. A finished short string can hold up
to 24 more requested bytes than before.

| Boundary | Owner |
| --- | --- |
| First and later capacities, bytes, limits | `builder_write_pair_preserves_each_bounded_prefix`, `builder_write_str_int_str_reserves_whole_append`, `json_body_growth_leaves_room_for_delimiters_within_limit` |

## Decision

Keep. Apple M1, release build, ns per finished string, smallest of seven runs,
the same on a repetition.

| Writes | 8 bytes | 32 bytes |
| --- | ---: | ---: |
| 1 of 5 bytes | 19.3 | 20.0 |
| 2 of 5 bytes | 42.7 | 26.3 |
| 4 of 5 bytes | 84.7 | 36.9 |
| 8 of 5 bytes | 139.4 | 89.1 |
| 16 of 5 bytes | 212.7 | 175.5 |
| 100 of 5 bytes | 781 | 742 |
| 4 of 20 bytes | 103.9 | 103.1 |
| `pkg.s3.presign` | 6412 | 5986 |
| `pkg.s3.request` | 6868 | 6391 |

Two million kept strings of 5 and then of 21 bytes: peak memory 165 MB before
and 133 MB after, because the longer ones no longer reserve 40 bytes.

Rejected: 64 bytes gains another 9 to 32 % at 8 and more pieces, but takes 197 MB
in the last case. Rounding every capacity up to 16 bytes gains nothing more.
