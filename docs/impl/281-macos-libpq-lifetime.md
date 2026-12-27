# macOS libpq image lifetime

The driver loads libpq only for explicit PostgreSQL tool operations.
Closing the last connection and releasing the symbol table can precede
thread exit. On macOS a client dependency may still have a thread cleanup
callback registered. A minimal libpq 19 worker reproduced the failure on
join after two successful connect, finish and close cycles.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Prepare and migrate | Share one libpq loader with the existing candidate order. On macOS keep the image resident with `RTLD_NODELETE` so cleanup code remains mapped through thread exit. The live `pkg_db_q3::postgres_native_prepare_describes_the_selected_query` and `pkg_db_q5a::postgres_required_migration_lifecycle` tests each run on a worker that exits after the operation. |
| Ownership and exits | Preserve immediate symbol resolution, fallback on open failure, and error propagation. On missing symbols, connection errors, early returns and success each acquired handle still receives one `dlclose`. Result and connection ownership, disposal and allocation stay unchanged. The migration owner exercises repeated opens, failures and recovery before worker exit. |
| Other callers | Keep normal loader flags for SQLite and other platforms. Check SQLite through `pkg_db_q5a::sqlite_required_forbidden_status_check_and_repair_close_the_state_matrix` and the live PostgreSQL owners on Linux. |

Only the host tool's image lifetime changes. No Align type, control flow,
generic, interface, cache, ABI or generated program changes. No performance claim.
