# Constant string columns

Apply [Plan13 §8.3](13-string-array-allocation-short-input-audit.md#83-shipped-2026-07-16--write-single-str-group-and-dictionary-results-directly)
to the existing strided dictionary encoder. Compare the leading run against
the first key and start the table at the first mismatch. A four-key scan
regressed mixed columns in local measurements, so the group-by crossover
does not carry over to dictionary encoding.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Formation and admission | Keep A34, the null and length checks and the unaligned input read. Normalize empty views for comparison and retain the first raw descriptor. Runtime `dict_encode_str_assigns_dense_ids_and_builds_the_dictionary` and `dict_encode_str_promotion_preserves_prefixes`. |
| Writes and branches | Publish id zero for the first run. A duplicate may succeed at capacity. A failed insertion leaves the failed row and suffix untouched. Seed once with id zero, then process the triggering row and remaining keys in order. Runtime `direct_str_outputs_stop_at_caller_capacity` and the promotion owner exercise both phases. |
| Storage and control | Caller-owned ids and dictionary, borrowed input, no new pointer lifetime or payload copy. Only the temporary map can disappear. No changes to types, moves, nulling, Drop, replacement, call/return, joins, generics, units, interfaces or cache keys. Runtime `a2_dict_encode_then_id_groupby_then_label_matches_string_groupby` and driver `soa` cover reuse and key admission. |
| Qualification | Compare matched release archives on columns with few and many distinct keys, including equal-length keys sharing a prefix. Verify all representatives and ids independently before timing. |

## Local comparison

On Apple M1 with Rust 1.96.1, compare 3980c45d and candidate release
archives over 65,536 rows. Seed each distinct key once, then select from
that set using a deterministic generator. Each row has separate bytes and
the last five encode the key as decimal digits. Check ids and the first
representative's exact address and length, including at capacity failure.

Median thread CPU ns per row over 20 alternating pairs after one warmup
fell from 6.41 to 2.76 for a constant eight-byte key and 10.31 to 3.40
for a constant 64-byte key. Across 2, 3, 4, 5, 8, 64, 1,024 and 65,536
distinct keys the change ranged from -3.1% to +0.6%. Mixed-column
differences varied between runs. The intended saving is the absent
temporary table and hashing for constant columns.
