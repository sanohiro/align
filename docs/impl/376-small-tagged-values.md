# Small tagged values in registers

A helper that returns `Result<i64, Error>` is inlined into the loop that
calls it, yet the loop still split the payload into eight bytes, froze and
joined them, and built the word again. [Plan 71](71-aggregate-layout-transport-drop-state-plan.md)
stores a payload in byte lanes and freezes the finished union. Two parts of
that spelling stop LLVM from seeing one word:

* `[8 x i8]` promotes to eight scalar values. [Plan 288](288-wide-tagged-storage.md)
  grouped lanes only from 64 bytes.
* The freeze after the payload store hides the stored value from the load.

Group every carrier whose size is a multiple of eight and whose alignment is
at least eight. When the payload types have no padding, freeze each payload
before its store and publish the loaded union as it is. The base is already
frozen, so every byte is defined either way.

## Closure matrix

| Boundary | Rule and owner |
| --- | --- |
| Formation | Plan 288 without the 64-byte minimum. Size, offsets, alignment, tags and refusals stay. Smaller or less aligned carriers keep byte lanes. Owners `wide_tagged_storage_preserves_extent_and_alignment` (8, 56 and 64 bytes, refused 12 and 65, low alignment) and `tagged_union_physical_map_omits_zero_values_and_overlays_variants`. |
| Definedness | A padded payload, or a `bool`, leaves undefined bytes when stored, so its union is still frozen after the store. The test is structural on the target layout: byte-width integers, floats, pointers, and arrays and structs of these without gaps. Gaps between payloads keep the frozen base. Owners `every_byte_coverage_rejects_padding`, `padded_payloads_freeze_the_completed_union`, `variants_with_omitted_active_payloads_freeze_sibling_storage`. |
| Transport | The carrier type changes how LLVM returns and passes unions. On arm64 up to eight groups now return in registers where a pointer was used. The Plan 71 classifier asks the target, so callers, callees, thunks and exports agree. Owners in `return_transport`, `move_return_cleanup` with small and large payloads, `wide_tagged_export`. |
| Ownership and control | No change to tags, moves, nulling, Drop, evaluation order or MIR. Existing `owned_tagged_payloads` and `value_control_flow` owners. |
| Constructors | Enum, Option and Result constructors share one function. SQLite callbacks and `None` keep the freeze after the store. |

## Decision

Keep both parts. Apple M1, macOS arm64, LLVM 22, baseline CPU, release
profile, runtime LTO off, one object per compiler and one harness. The
baseline compiler is this branch before the change. Results were equal in
every run. Nanoseconds per element or call, median of alternating processes:

| Loop over 4,096 elements, a quarter negative | Before | After | Change |
| --- | ---: | ---: | ---: |
| `Result` joined from two `if` arms, `?` | 1.461 | 0.490 | −66% |
| same, `else` with a default | 1.453 | 0.285 | −80% |
| `Option<i32>`, `else` | 0.388 | 0.084 | −78% |
| `Option<i64>`, `else` | 0.383 | 0.362 | −5% |
| `Result<f64, Error>`, `else` | 1.039 | 0.940 | −9% |
| early-return `Result<i64, Error>`, `?` | 0.644 | 0.645 | 0% |
| `Option<slice<i64>>` | 0.531 | 0.527 | −1% |

At 16 elements the changes range from +1% to −79%.

| Call that is not inlined | Before | After | Change |
| --- | ---: | ---: | ---: |
| `Result<i64, Error>` | 2.578 | 1.622 | −37% |
| `Option` of two words | 3.230 | 2.261 | −30% |
| `Result<str, Error>` | 3.199 | 2.261 | −29% |
| `Result` of four words | 7.205 | 2.252 | −69% |
| `Result` of seven words | 13.605 | 3.230 | −76% |

One case is slower. Forty nested `Result<str, Error>` calls, each testing
the result of the next, took 4.59 instead of 3.49 ns per call: the tag is
now selected instead of branched on, which chains the returns. With one or
three nested calls the same function is 42% and 57% faster.

Object text of align-media `vace` fell from 231,968 to 175,156 bytes and of
`safetensors` from 119,264 to 101,732. Emitting their objects took 6.4
instead of 7.8 seconds and 3.9 instead of 4.5.

Rejected: grouping alone (short `f64` loop +36%), early freeze alone (−59% on
the joined `else` loop, where both give −80%), and freezing each payload field
separately (16-element loops up to +47%).
