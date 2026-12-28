# Skip redundant reserves for single record and string pushes

[Rust Vec push](https://github.com/rust-lang/rust/blob/1.96.1/library/alloc/src/vec/mod.rs#L1035-L1045)
tests the recorded capacity before calling the growth helper. Align
already guards generated scalar heap pushes and [bulk heap appends](366-small-heap-appends.md).
Before this change the shared runtime destination calculation for
record, scalar and string pushes
called the general reserve path on every element.

## Closure matrix

| Case | Invariant and owner |
| --- | --- |
| Heap with a heap or stack header | For a valid positive stride and `len < cap`, the checked allocation proves that the next count and the byte end fit the signed limit. Use the same offset and existing writes. Preserve all capacity, allocation, OOM and abort paths on misses. Check `array_builder_reads_initialized_prefix`, `array_builder_read_failures` and `m12_array_builder`. |
| Other storage | Zero stride still performs the signed count check and returns the same aligned sentinel. Region reservations still check both count and actual tail space. Preserve arena pointer stability, chunk links, count publication, readiness, construction, moves, nulling, return and Drop. Check `region_array_builder`, `array_builder_transfer` and zero-stride hard errors. |
| Measurements | Alternate release archives on the same generated objects for align-media Point triples, align-voice vocabulary entries with owned keys, and align-llm string arrays. Compare exact reservation and growth. Observe call and allocation parity separately from timing. Check linked text. No ABI, MIR, source semantics, serialization or cache changes. |

## Decision

Keep the capacity check. On macOS arm64, both ordinary and allocation
observer links passed 304 cases per release archive. Allocation traces
and push counts matched. Linked text increased by 64 bytes. Across
32 alternating pairs the generated loops gave these median paired
changes. Timing includes cloning nonempty strings and any payload growth,
excluding initial construction, freeze and disposal.

| Input | Presized | Starting empty |
| --- | ---: | ---: |
| 134 interpolated Point records | −26.0% | −16.7% |
| 160,000 strings | −10.0% | −10.5% |
| 160,000 records with owned keys | −9.8% | −8.15% |
| 160,000 empty strings | −30.0% | −28.1% |

The first push with no reservation still calls the growth helper.
The four singleton growth cases cost 1.6–3.4% extra in this run,
with less than 1 ns between arm medians. Inputs are synthetic and
exclude tokenizer, file and model execution.
