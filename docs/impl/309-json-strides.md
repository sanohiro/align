# JSON document traversal by child width

[Plan 298](298-json-runtime.md) records the number of tape nodes per child
when all children occupy the same width. Scalar keys occupy one node before
each object value. [System.Text.Json](https://github.com/dotnet/runtime/blob/v9.0.0/src/libraries/System.Text.Json/src/System/Text/Json/Document/JsonDocument.cs#L154-L193)
addresses simple array elements by position and walks complex rows. Align's
existing proof covers uniform nested subtrees too. Its keys precede the
value by one row, as in [System.Text.Json property lookup](https://github.com/dotnet/runtime/blob/v9.0.0/src/libraries/System.Text.Json/src/System/Text/Json/Document/JsonDocument.TryGetProperty.cs#L149-L219).
Align keeps forward lookup so that the first duplicate wins.

## Implementation closure

| Path | Invariant | Runtime owner |
| --- | --- | --- |
| Parse and classify | Keep the validated tape, node width, sibling links and [escaped string tags](306-json-access.md). Only nonempty containers with nonzero stride admit arithmetic. Each child starts at parent + 1 + ordinal × stride and ends at most at the exclusive subtree end, which fits u32. A key occupies exactly one node. Equal widths allow different kinds. Empty or mixed widths retain existing behavior. | `json_doc_uniform_and_mixed_widths`, `json_doc_malformed_is_err` |
| Materialize | Emit one handle on the same tape per ordinal, pointing at the array element or object value. Avoid reading children for known widths. Preserve the checked header allocation in the caller's arena, complete initialization before publication, order including duplicates and the empty result for Missing and scalars. | `json_doc_elems_materializes_a_level`, `json_doc_keys_order_decoding_arena_and_empty_matrix`, `json_doc_uniform_and_mixed_widths` |
| Lookup | Advance by the proven member width for uniform objects. Compare keys in forward order with the current clean and escaped comparisons. Return the first matching value even across equivalent spellings. Keep embedded NUL, miss, raw range normalization, early exit and no allocation. | `json_doc_duplicate_key_first_wins`, `json_doc_string_metadata`, `json_doc_uniform_and_mixed_widths`, `json_doc_missing_propagates_and_wrong_type_is_none` |

Both paths use existing private metadata and runtime operations. Keep
Copy handles, input and arena lifetimes, allocation classes and cleanup
unchanged. Construction, moves, source nulling, replacement, Drop and
returns through branches, loops, joins and error propagation retain their
current lowering. No change to APIs, ABI, generic instances, interfaces,
cache inputs or either compilation mode.

## Local comparison

Compare the release runtime with `8d6ec452` on Apple M1, Rust 1.96.1.
Use one C caller and check the loaded library identities. Parse each fixture
once per runtime as the second child of `[false, fixture, null]`. Check every
materialized handle against independently counted tape positions before
timing. Time `elems()` including allocation and reset of a separate destination
arena. Check the returned length on each call. For `get()`, check the tape
and selected node each time. Exclude parsing and fixture construction.

Use three runs of 31 alternating pairs after five warmup pairs. Each sample
times `1 + floor(65536 / (1 + visited entries))` calls on the thread CPU
clock. Report the median of the three per-run median times per call.
Keys are `k` plus a six-digit zero-based ordinal. Values are that ordinal
or a score row `["itemN",-12.56781234]` with decimal ordinal N. For mixed
widths use a score row every third entry starting at zero. The large cases
model the sizes used in voice and media vocabulary loading.

| Operation | Entries | Before (µs) | After (µs) |
| --- | ---: | ---: | ---: |
| `elems()`, integer object | 151,000 | 636.25 | 26.00 |
| `elems()`, score array | 256,300 | 567.04 | 68.29 |
| `elems()`, mixed object | 8,192 | 33.02 | 33.42 |
| Last key, integer object | 151,000 | 682.21 | 401.04 |
| Missing `k999999`, integer object | 151,000 | 688.50 | 403.67 |
| Missing `absent`, integer object | 151,000 | 645.92 | 106.96 |
| Last key, mixed object | 8,192 | 36.48 | 36.02 |
| Last key, all keys starting with `\u006b` | 1,024 | 15.17 | 15.21 |

Keep both paths. The first key of the mixed object rose from 7.12 to
7.45 ns. Looking up `absent` in a four-member integer object rose from
5.46 to 5.55 ns. The two function bodies together grew from 848 to 1,152
bytes by adjacent Mach-O symbol offsets. The uniform materialization loop
writes four handles per iteration without loading child nodes, followed by
a scalar tail. These timings cover the accessors alone.
