# JSON runtime implementation audit

The changes below stay inside the runtime. Existing generated calls, type
validation, generic specialization, interfaces, caches and both link modes
are unchanged. All source exits and joins see the same success or failure
records and use the same move, replacement and Drop paths.

| Path | Construction, validation and ownership | Owner |
| --- | --- | --- |
| Document indexing | Build the common direct-child width in the spare container word. Include the key for members. Mixed widths keep sibling walks. Only use a stride after kind and index guards. No extra arena storage or lifetime changes. | `json_doc_uniform_and_mixed_widths`, `json_doc_missing_propagates_and_wrong_type_is_none` |
| Key matching | An escape strictly shrinks its source. Equal lengths need exact bytes and a clean span. Decode longer spellings with the same grammar. Preserve first match and embedded NUL. | `json_doc_duplicate_key_first_wins`, `json_doc_uniform_and_mixed_widths` |
| Decimal access | Only the validated number span reaches the shared checked byte parser. Keep form selection, bounds, float handling and failure writes at their original boundaries. | `json_doc_number_form_selects_accessor`, `str_parse_i64_short_boundary_matches_decimal_oracle` |
| Scalar arrays | Stage one pass in an inline prefix, spilling to a Rust vector on growth. Drop staging on every bad element, delimiter, range or suffix. Publish exactly once after validation, leaving empty arrays null. | `json_decode_array_inline_and_spill_bytes`, `json_decode_array_range_checks_integers`, `json_array_inline_staging`, `json_string_array_root` |
| String arrays | Preserve plan 183's exact allocation and error accounting. Every completed string remains owned by the staging list until publication. On error free each payload once in order. A Rust vector cannot be passed to Align free. | `json_string_array_root_grammar_and_cleanup`, `json_owned_string_array_mid_element_failure_frees_staging_payloads`, `fs_read_dir_lists_and_deep_frees`, `dns_resolve_localhost_yields_loopback` |

Compare parse, indexed access, key lookup, number access and array decode
against the same inputs on the previous runtime. Timing is local evidence.

The trial uses the existing inline-to-vector layout of HTTP header spans.
The final exact copy stays at the allocation boundary. A second counting pass
regressed large scalar arrays in plan 13. Allocating the eventual spine during
parsing would add an Align allocation on malformed input. Registering raw
storage at publication would change the meaning of the allocation probes.
