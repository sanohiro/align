# Complete scalar slice append

[Rust's slice extension](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/spec_extend.rs#L50-L59)
uses the entire remaining slice for Copy elements. In align-voice
speech_stream the output builder already has an owner. After a fallible
send the function resets its index and pushes an immutable PCM suffix,
then calls a fallible rewind. [Plan 339](339-counted-slice-copies.md)
handles a different case where a complete factory returns a new array.

## Implementation closure

| Path | Invariant and verification |
| --- | --- |
| Recognition | Share the checked Plan 339 loop skeleton. In straight-line function statements require a non-parameter mutable i64 local initialized or assigned zero, immediately followed by a unit loop. Require just the accepted break at index >= or == source.len(), one nonmoving push of exactly source[index] into a direct mutable builder and a unit increment. Same immutable direct slice descriptor, stable builder, scalar integer widths 8/16/32/64, float widths 32/64 or char only. No bool normalization, owning values, record moves, offsets, alternate bounds, effects or divergent bodies. Check m12_array_builder counted_builder_borrowed_copy and counted_slice_append including near misses. |
| Lifetime | Only checked bodies after specialization. A builder exposes no view of unfinished storage. Shared arena allocations remain disjoint. Read an immutable by-value slice parameter or an immutable local slice and a distinct builder local or exclusive parameter. A73 copies only initialized primitive bytes and retains no descriptor. Keep both owners live, all existing borrowing and source-level lifetime checks, particularly validation of explicit append. No new alias metadata, Drop, replacement, flag transfer or source nulling. |
| Emission | Leave zero initialization and adjacent effects in order. Emit the existing ArrayBuilderAppend operation and store the same length as the final index. For valid slices neither bound permits an out-of-range read or signed index overflow. No operation on empty payloads, same output length and bits including NaNs, signed zeros and existing prefix. Heap growth may skip intermediate resizes with no observable partial result. Preserve checked limits and hard allocation failure, arena chunk boundaries and final owner. Verify region_array_builder_append_preserves_push_chunks, region_array_builder_rejects_invalid_ffi_layout_before_allocation and local observer. |
| Edges | Match no other control flow. Preserve adjacent propagation, branch/loop joins, match, else, map_err, early exits, malformed input rejection, function results, source debug location and arena cleanup. No changes to types, ABI, validation, per-unit inputs, interfaces or cache. Exercise a shifted view of a local array and borrowed destination across a fallible call, plus empty, reset, prefix and later index reads. Run m12_array_builder and fb_region. |
| Comparison | Use a fixed runtime, compare explicit append, fresh and reset index loops. Check bytes and ownership on heap and arena, plus allocation count, growth and pre-sizing. Time generated functions on short, frame and stream lengths including 1,920 and 576,000 samples. |

## Local decision

Keep the append lowering. Link macOS arm64 release objects to one
runtime and compare 20 alternating pairs of thread CPU batches. Pre-fill
three samples in each distinct heap builder and time the reset-index
loop plus final index capture. Include growth. Exclude input setup,
freeze, checking and disposal. The two loop objects each shrink from
144 to 48 bytes of text, matching explicit append.

| Samples | Capacity | Before ns | After ns | Growth requests before → after |
| ---: | --- | ---: | ---: | ---: |
| 0 | pre-sized | 2.000 | 2.235 | 0 → 0 |
| 1 | pre-sized | 3.88 | 8.48 | 0 → 0 |
| 8 | pre-sized | 17.35 | 8.76 | 0 → 0 |
| 1,920 | pre-sized | 3,879 | 322 | 0 → 0 |
| 1,920 | grow | 4,471 | 464 | 10 → 1 |
| 576,000 | pre-sized | 1,167,555 | 36,609 | 0 → 0 |
| 576,000 | grow | 1,212,833 | 37,052 | 19 → 1 |

The helper call costs extra on very short pre-sized inputs. Avoid
duplicating the scalar path in every generated function. At 576,000
samples with growth, requested bytes including resizes fell from
8,388,592 to 4,194,304 with the same final payload capacity. Both
normal and allocation-observed links checked 720 cases per arm,
including heap and arena builders, offset inputs, noncanonical NaN payloads and signed zero. No change to the
source-level region check on an explicit append.
