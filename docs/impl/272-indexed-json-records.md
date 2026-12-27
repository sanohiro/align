# Indexed JSON record inputs (voice V010)

The voice planner has to name a row in a helper solely to encode it. Media
AM-R11 uses stable fields and LLM uses named records. Both keep Plan227.
This fills a library composition gap. The ordinary typed helper already works
and no new borrow place, projection permission or collection type is needed.

## Public contract and implementation closure matrix

| Boundary | Rule and owner |
| --- | --- |
| Formation | After import and arity, `json.encode(rows[i])` and `json.encode_bounded(rows[i], max_bytes)` select an ordinary record element of a stable named fixed array, dynamic AoS array or slice, including field paths and already admitted borrowed roots. Apply the existing indexed shared-call gate to Move records and ordinary indexed value gate to Copy records. Then require the normal complete record schema, then exact i64 cap if present. No default cap or typed render options. Primitive elements, temporary bases, indexed subfields and SoA stay excluded. Driver owner `json_field_encode::indexed_record_domain`. |
| Evaluation and ownership | Evaluate the index once with ordinary i64 context and hard bounds semantics, then the cap once. Move records use the existing immediate shared borrow, reserving the source through index, later arguments and call. No transfer, clone, nulling, replacement, input allocation or Drop. Copy records pass the ordinary indexed Copy snapshot with existing backing lifetimes. Terminating arguments skip subsequent work. Reject moved, expired or overlapping inputs as for the equivalent call. Owners `indexed_record_domain`, `indexed_record_lifecycle` and `borrowed_params::indexed_shared_borrow_preserves_termination_and_bounds_order`. |
| Return and cleanup | Unchanged `Result<string, Error>`, independent owned UTF-8 output, declaration order and escaping. Exact fit succeeds. Negative/short cap or nonfinite number returns Error.Invalid without partial output. Allocation failure retains terminal policy. `indexed_record_lifecycle` covers distinct eager siblings, failure then reuse, owner scope exit, control joins and early exits, plus existing `field_output_lifecycle_and_control` for builder cleanup, arena, if/match/else/?/map_err and loop joins. |
| Representation | Sema specializes a private encoder per concrete nominal record and bound mode using the ordinary monomorph name and type argument contract, deduplicated per program. It calls it via normal Call with BorrowedIndex at Borrow or Index at ByValue, optional cap second. The body runs the same JsonEncode plan on parameter zero and optional i64 parameter one. No synthetic caller owner, extra schema walker, new IR, backend or runtime ABI. Existing checked HIR owners `move_slice_records_reject_forged_shapes` and `json_field_source_and_piece_identity_matrix` enforce the two boundaries. |
| Identity | No new exported symbol, interface format, CLI input or global state. Recheck imported source, including generic instances. Existing compiler and structural code identity invalidate caches. Extend `imported_generic_field_whole_per_unit_cache` for cold/hit native parity. No performance promise. |
| Normative sources | Amend Plan227, draft, language-spec, design-notes, open-questions, native boundary 17, HIR ledger 19 and core-design JSON in both languages. |

Plans 28, 165, 227 and 238 and ledger 19 establish the two existing
boundaries. The direct call already guards each dynamic index, including its terminating paths.
Keeping the index outside JsonEncode avoids duplicating side effects in its
field pieces. Its existing local source covers both Pieces and Owned.
A monomorph has concrete type arguments and no closure captures. Template
validation discards its helper requests. Concrete rechecking regenerates them. Both encoders need one call path and the same schema checks.
