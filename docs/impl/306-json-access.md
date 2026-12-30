# JSON document access and index emission

Both experiments are private runtime changes. Existing type checks, lowering,
generic instances, interfaces, cache identity, whole-program and per-unit calls
use the same ABI. A document remains a Copy handle tied to input and parse
arena. Moves, replacement, Drop and control flow (branches, joins, loops,
early exits and error propagation) see identical results and allocation sites.

| Path | Invariant | Owner |
| --- | --- | --- |
| Parse keys and values | Consume the validated token once. Leave raw spans, sibling indices and the 16-byte node width intact. Keep the plain string tag. Encode the positive raw-minus-decoded byte count above the reserved tags in the private kind word. Every escape consumes at most six bytes per decoded byte, leaving room for all tags even at the input cap. Check arithmetic. Malformed grammar or UTF-8 publishes no tape. | `json_doc_string_metadata`, `json_doc_malformed_is_err`, `json_doc_failures_publish_only_invalid_and_recover` |
| Read, lookup and render | Map both forms to Str at kind and encoder boundaries. Preserve exact raw tokens, re-escape policy, limits and malformed metadata rejection. Clean reads borrow immutable input. Escaped reads allocate the exact decoded length in the original destination arena and require exact checked decode before publication. First decoded key match wins without allocation. | `json_doc_string_metadata`, `json_doc_keys_order_decoding_arena_and_empty_matrix`, `json_doc_uniform_and_mixed_widths`, `json_doc_render_policy_and_bound_matrix`, `json_doc_encode_depth_metadata_and_early_stop` |
| SIMD index trial | (Index removed by [plan 412](412-json-rows-in-one-pass.md).) Keep quote and backslash carry, scalar tail and dispatch intact. Append only actual offsets in ascending order, including dense blocks. No speculative stores or new CPU requirement. | `json_decode_index_simd_matches_scalar_oracle` |

Compare identical clean, escaped and mixed documents on the two runtimes.
Compare dense, sparse and mixed masks before selecting an emission loop.
Timings are local evidence.

## Decisions and measurements

[System.Text.Json](https://github.com/dotnet/runtime/blob/v9.0.0/src/libraries/System.Text.Json/src/System/Text/Json/Document/JsonDocument.cs#L1054-L1089)
records whether a property name or string contains escapes. Align's shared
tokenizer also knows the exact decoded length. For an escaped span of `b`
bytes, store `6 + b - decoded`. Since `ceil(b / 6) <= decoded < b`, this
neither collides with public kinds 0–6 nor overflows at maximum input length.
The string accessor checks both the bounds and the exact output count. Clean
key lookup compares the bytes directly. Escaped lookup keeps the existing
streaming comparison. An extra decoded-length check there slowed down the
case with many same-length escaped keys.

[simdjson](https://github.com/simdjson/simdjson/blob/v3.12.3/src/generic/stage1/json_structural_indexer.h#L65-L114)
groups positions from a mask. The NEON experiment compared groups of two,
four and eight. Keep eight with an empty-mask guard, a normal slice append
for full groups and one push per remaining offset. AVX2 and scalar retain
their original loops pending measurements on those targets.

Local Apple Silicon measurements use thread CPU time against `219b1fc4`,
alternating the order of each pair. Each run has five warmups and 31 pairs.
The isolated index test compiles both NEON functions with `rustc -O`, checks
all offsets against the scalar loop and processes eight roughly 512 KiB
inputs per observation. With fresh output vectors as in the decoders, three
runs gave median time reductions of 18–21% on mixed records with nested
fields, 17–27% on empty objects and 4–16% on deeply nested arrays. Records
with three integer fields varied from 3% faster to 8% slower. Wide records
were within 3%. These measure index construction alone.

Three matched release runtime runs also verify the resulting views, values,
counts and loaded library identities. Median paired changes across runs are
shown below. The 4 MiB input is one quoted ASCII string. Keys are numbered
from 0 through 1,023 with fixed-width digits and an optional escaped first
letter. Record-array decode selects a single integer column and includes
grammar validation, indexing and output construction.

| Operation | Observed change |
| --- | --- |
| Parse 4 MiB, then time `as_str` separately | Parse within 0.5%. The read avoids a scan, from about 267 µs to below 0.1 µs. |
| `as_str` with one Unicode escape per 1,024 decoded bytes or per byte | 46–53% less time |
| Read the last key, then separately materialize all keys | Plain 59% and 32–33% less time respectively. Escaped 38–39% and 43–44% less. |
| Look up the first key, last key or a short absent name | Plain 65%, 1–2% and 62–68% less time respectively. Escaped hits took 2–3% longer and misses stayed within 0.5%. Parsing an all-escaped key table took 2–5% longer. |
| Decode roughly 512 KiB with unselected arrays of 64 empty objects or 64 nested arrays | 8% and 2–6% less time respectively. Small flat and mixed records stayed within 2%. Wide text records took 1–3.5% longer. |
