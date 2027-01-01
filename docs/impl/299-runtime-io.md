# Runtime I/O implementation closure

`buffer_put_widths_at_logical_cursor` is gone since [plan 469](469-puts-in-the-program.md): a put stands in the program.

These substitutions leave Align types, MIR, validation, moves, caller-slot
nulling, Drop, replacement and return unchanged. Whole-program, per-unit and
generic calls use the same runtime entries. No interface or ABI change.
Source branches, loops and early exits reach the existing owners below.

| Path | Invariants and bounds | Owner in `align_runtime` |
| --- | --- | --- |
| `buffer.put` | Reject invalid widths before truncation. Append low bytes in either order at the logical cursor, including unaligned and odd widths. Keep storage growth, allocation provenance and the visible capacity floor. | `buffer_put_widths_at_logical_cursor`, `buffer_put_append_are_null_and_bounds_safe`, `buffer_storage::` |
| HTTP/1 respond and stream rejection | Serialize only the framed head. Borrow the builder's body through the synchronous gather write. Keep HEAD length without body, status rejection, empty framing, SIGPIPE policy, partial progress, deadline and mode restoration. Only successful persistent responses park the fd. All other returns retain existing consuming cleanup. | `http_serialize_reserves_exactly_what_it_writes`, `http_response_budget_partial_retry_head_and_mode_restoration`, `http_response_budget_every_expiry_and_native_failure_closes_without_parking`, stream rejection tests |
| Process preparation | Preserve final environment order, raw inherited bytes, override validation, PATH search and NUL rejection. Check aggregate size. Finish one byte block before collecting pointers and the null sentinel. Keep both vectors alive in `Prepared` through launch or error cleanup on each platform. | `prepared_target_search_and_environment`, `prepared_environment_block`, `prepared_path_allocation_probe` (alloc-count), `native_launch_error_and_final_environment` |

Compare local release builds for fixed-width append throughput. Check the
HTTP body address and exact head reservation, and the environment pointer
offsets and sentinel directly. No wall-clock threshold is a correctness gate.
