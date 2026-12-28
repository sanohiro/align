# Small tagged values in registers

A helper that returns `Result<i64, Error>` is inlined into the loop that
calls it, yet the loop still split the payload into eight bytes, froze and
joined them, and built the word again. [Plan 71](71-aggregate-layout-transport-drop-state-plan.md)
stores a payload in byte lanes and freezes the finished union. Two parts of
that spelling stop LLVM from seeing one word:

* `[8 x i8]` promotes to eight scalar values. [Plan 288](288-wide-tagged-storage.md)
  grouped lanes only from 64 bytes.
* The freeze after the payload store hides the stored value from the load.

Bytes were kept apart so that padding could not spoil its neighbors. A
payload without padding does not need that. Freeze it before its store into
the already frozen base: every byte is then defined. If this holds for every
variant, store the union in integer lanes as wide as its alignment, at most
eight bytes. Otherwise use Plan 288 vectors without the 64-byte minimum.

## Closure matrix

| Boundary | Rule and owner |
| --- | --- |
| Formation | `freezes_before_store` decides both the lanes and the freeze, from the target layout. It accepts at most 24 parts per variant, counting nested aggregates, whose scalars have whole bytes and whose structs and arrays have no gaps. Size, offsets, alignment, tags and refusals stay. Owners `wide_tagged_storage_preserves_extent_and_alignment`, `tagged_union_physical_map_omits_zero_values_and_overlays_variants`, `every_byte_coverage_rejects_padding`. |
| Definedness | An integer lane is undefined if any of its bytes is poison. Only constructors store into a union: they freeze the base, then such payloads. `clone_in` copies a complete value and replaces loaded fields; the SQLite callback stores call results that fill whole lanes; JSON decoding writes memory at unchanged offsets. Padded payloads, `bool` and long payloads keep the freeze after the store and never share a type with integer lanes. Owners `padded_and_long_payloads_freeze_the_completed_union`, `variants_with_omitted_active_payloads_freeze_sibling_storage`, `option_none_uses_the_frozen_union_constructor_before_a_join`. |
| Transport | The carrier type changes how LLVM returns and passes unions. Small results now use registers where arm64 used a pointer. The Plan 71 classifier asks the target, so callers, callees, thunks and exports agree. Owners `owned_tagged_payloads::small_tagged_transport` and `wide_tagged_export`, `move_return_cleanup` with small and large payloads. |
| Ownership and control | No change to tags, moves, nulling, Drop, evaluation order or MIR. Existing `owned_tagged_payloads` and `value_control_flow` owners. |
| Constructors | Enum, Option and Result constructors share one function. |

## Decision

Keep it. Apple M1, macOS arm64, LLVM 22, baseline CPU, release profile,
runtime LTO off, one object per compiler and one harness. The baseline
compiler is this branch before the change. Results were equal in every
run. Nanoseconds per element or call, median of alternating processes:

| Loop over 4,096 elements, a quarter negative | Before | After | Change |
| --- | ---: | ---: | ---: |
| `Result` joined from two `if` arms, `?` | 1.426 | 0.486 | −66% |
| same, `else` with a default | 1.432 | 0.280 | −80% |
| `Option<i32>`, `else` | 0.382 | 0.081 | −79% |
| `Option<i64>`, `else` | 0.384 | 0.358 | −7% |
| `Result<f64, Error>`, `else` | 0.995 | 0.932 | −6% |
| early-return `Result<i64, Error>`, `?` | 0.634 | 0.634 | 0% |
| `Option<slice<i64>>` | 0.530 | 0.522 | −1% |

At 16 elements the changes range from +1% to −79%.

| Call that is not inlined | Before | After | Change |
| --- | ---: | ---: | ---: |
| `Result<i64, Error>` | 2.677 | 1.673 | −37% |
| `Option` of two words | 3.342 | 2.344 | −30% |
| `Result<str, Error>` | 3.264 | 2.308 | −29% |
| `Result` of four words | 7.422 | 2.339 | −68% |
| `Result` of seven words | 13.803 | 2.636 | −81% |

Forty nested calls gain 61% to 88%. Object text of align-media `vace` fell
from 231,968 to 160,040 bytes and of `safetensors` from 119,264 to 96,532.
Emitting their objects took about 5.3 instead of 6.9 seconds and 3.3
instead of 3.8. The gains are measured on arm64 only.

Rejected:

* Vectors for every carrier. Integer lanes are up to 30% faster in calls,
  61% to 71% faster in most nested ones, and save another 8% of `vace`
  text. With vectors, nested `Result<str, Error>` calls lost 31% to the
  baseline.
* Grouping without the early freeze (short `f64` loop +36%), or the early
  freeze without grouping (−59% on the joined `else` loop instead of −80%).
* Freezing each payload field separately (16-element loops up to +47%).
* An early freeze of long payloads. Wrapping a 5,184-byte array compiled no
  faster and to the same size within 68 bytes, so they keep the grouped path.
