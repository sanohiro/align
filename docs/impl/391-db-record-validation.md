# Checking of `pkg.db` records per row

Every accessor of a rows record, and every function which reads one value of a
row, first checks the complete record it was given. The checks have to stay: a
record which another ABI version made must not be followed. But one
`pkg.db.next` of three columns made about ten checks of the rows header and
twelve of the driver context, each with 25 to 30 loads. `sample` found half of
the time of a SQLite scan in the two functions. A C loop over the same table
needs 75 ns per row; `next` needed 276 ns.

- `rows_header_valid` and `context_base_valid` compare neighbouring small
  fields, with the reserved bytes between them, in one load. They accept the
  same records as before, and follow the pointers to the batch plan and to the
  context only after every former check which came before them. Every supported
  target is little-endian.
- `next`, and `next_batch` and the row lookup on PostgreSQL, read the fields
  they need with one check, `rows_header`. They check again after each step
  which can change the record.
- A versioned entry which calls another one after it has checked the context
  calls its body, `validate_ready_field` or `prepare_ready_row`.
- The name of a column is asked for only where it is compared. It was asked for
  in every row, and compared once per result.

| Boundary | Owner |
| --- | --- |
| Records accepted: every single-bit change of nine valid shapes | `single_bit_changes` in `postgres_binary_protocol_and_plan_boundaries_are_exact` |
| Order: a SQLite record without a statement and with an unreadable context | the same owner |
| Malformed, closed and poisoned records; both drivers; live PostgreSQL | existing `pkg_db_*` suites through `scripts/db-verify-local.sh` |

The sums in the first owner were taken from the former functions. The two
versions also agreed on 20 million random records of each kind with up to three
changed fields; 37 % and 49 % of them were valid. Such comparisons do not show the order
of the checks: review found a rows record whose context was read too early.

## Decision

Keep. Apple M1, release build, rows of `i64`, `str` of 20 bytes and `f64`, time
per row. PostgreSQL rows were received before the time was taken.

| Operation | Before | After |
| --- | ---: | ---: |
| SQLite `next` | 276 ns | 169 ns |
| SQLite `next_batch`, 1,024 rows | 192 ns | 146 ns |
| PostgreSQL `next` | 271 ns | 149 ns |
| PostgreSQL `next_batch`, 1,024 rows | 223 ns | 135 ns |
| SQLite insert by `execute` | 1.59 µs | 1.59 µs |

`--thin-lto` did not remove the repeated checks: `next` still took 276 ns.
