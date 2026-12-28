# JSON member traversal

[System.Text.Json](https://github.com/dotnet/runtime/blob/v9.0.0/src/libraries/System.Text.Json/src/System/Text/Json/Document/JsonDocument.TryGetProperty.cs#L136-L181)
uses adjacency between a property and its value. Keep the forward
order of [Plan 309](309-json-strides.md). As in
[simdjson](https://github.com/simdjson/simdjson/blob/v3.12.3/include/simdjson/generic/ondemand/value_iterator-inl.h#L166-L188),
skip the complete value after a miss. No mutable reader cursor is
needed. Only the way we locate an existing node changes.

## Implementation closure

| Path | Invariant and owner |
| --- | --- |
| Parser | Keep the validated 16-byte tape. In `DocBuilder::object`, a member starts with one scalar key at k, then its nonempty value subtree at k + 1. Both fit before the parent's exclusive u32 end. For the last member, the value's next is that end. Never read it as a key. Check `json_doc_malformed_is_err` and `json_doc_uniform_and_mixed_widths`. |
| Lookup | Skip the dependent key link on mixed-width misses and indexed walks. Preserve single-node escaped keys, embedded NUL, duplicate first match and bounds. Check `json_doc_duplicate_key_first_wins`, `json_doc_string_metadata` and the mixed owner. |
| Bulk | Reuse the exact object stride when present. For mixed shapes, use the same adjacent value position. Array elements remain at the child position. Keep allocation checks, borrowed strings, escaped decoding into the correct arena, exact writes in order, empty and Missing views. Check the mixed owner, `json_doc_keys_order_decoding_arena_and_empty_matrix`, `json_doc_elems_materializes_a_level` and driver `json_doc_keys`. |
| Cost | Compare release runtimes on pre-parsed data including nested, empty, duplicate, escaped and clean members. Measure the variable-rank index loop in align-media's safetensors reader separately from voice's vocabulary keys and values and check array controls in the mixed owner. |

This reuses the private tape proof and existing pointer bounds. No
change to public types, ABI, ownership, cleanup, moves, replacement,
returns, errors, control flow in callers, generic instances, interface
identity or allocation strategy in either compilation mode.

## Local comparison

On Apple Silicon, the same C caller checked both release archives on
seven pre-parsed objects inside an outer array. Median thread CPU
time over 31 alternating pairs after five warmups, in microseconds
per operation or complete walk:

| Input | Operation | Before | After |
| --- | --- | ---: | ---: |
| 1,023 variable-rank tensors plus metadata | walk header | 3,047 | 1,202 |
| 1,024 fixed-rank tensors | walk header | 36.3 | 36.0 |
| 151,000 scalar entries | keys and values | 681 | 235 |
| 8,192 mixed entries | keys | 33.9 | 17.0 |
| 8,192 mixed entries | values | 32.2 | 18.5 |
| 8,192 mixed entries | missing property | 35.0 | 20.9 |

Advance before decoding in the bulk key loop. Doing that in lookup
also slowed first hits by up to 10%, so lookup advances only on a
miss. With 1,024 escaped mixed keys, keys and late or missing lookups
cost 1.0–1.4% more, while values and last-key indexing cost 41–50%
less. A repeated mixed-width index walk is still quadratic. The
measurements exclude parsing and file I/O.
