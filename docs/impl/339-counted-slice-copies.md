# Direct collection from a complete view

The LLM prompt task copies stdout and stderr using a by-value byte
slice, a default builder and an equality guard. Like [Rust's slice
extension](https://github.com/rust-lang/rust/blob/1.85.0/library/alloc/src/vec/spec_extend.rs#L50-L59),
a proven complete traversal can reserve once. Use the existing
[Plan 324](324-borrowed-array-copy.md) direct loop, including when
the input view starts within a larger array.

## Implementation closure

| Boundary | Invariant and owner |
| --- | --- |
| Admission | Keep the full scalar builder factory skeleton and reject bool. Accept exactly one shared borrowed dynamic array or one by-value slice of the result element type. The entire bound must read that local's length. Demand a zero capacity literal or the identical descriptor's length, plus an exact same-local read at the current index. Exclude casts, offsets, different descriptors, extra control, early exits, captured or mutable sources, regions and moved arrays. Extend the existing `m12_array_builder` copy matrix and negative controls. |
| Bound | The length of a valid descriptor is nonnegative. Both equality and greater-or-equal guarantee exactly the same iterations from zero by one. Reuse one descriptor load for the length and source element, one checked stride product, and the same count for the exit and result. Never read an empty source. No new representation or unsafe operation. |
| Ownership | Preserve the independent result and its dynamic cleanup bit. No capture, source alias in the output, input nulling, transfer or input Drop. Keep [Plan 287](287-counted-array-builders.md) allocation behavior for default builders, replacing private header and growth with one exact payload request before a nonfallible loop. Preserve Plan 324 explicit capacity failure behavior. Check empty, shifted and retained input, writes and replacement in whole, per-unit and cache replay. No change to generic handling, interfaces, ABI, error propagation or joins. |
| Cost | Compare the exact byte-copy source from the LLM consumer. Check every element, independent writes, caller retention after result release and the existing explicit-capacity borrowed-array control. Record size and time for short and long inputs. |

## Local results

On arm64 macOS the baseline release IR for the LLM copy changed from
three builder call sites to one checked allocation and a memcpy.
The object text shrank from 144 to 88 bytes. The existing borrowed
array control object stayed byte-identical. The same source, native
caller and runtime were used on both sides with runtime LTO disabled.

All 4,116 inputs per version passed full content and ownership checks.
These include shifted views of lengths 0 through 4,097 and both
null and nonnull empty inputs. The caller checked disjoint ranges,
independent mutation and the intact source after freeing the result.

The timed call includes verification of ownership, extent, disjointness
and endpoints, and releases the result. The reusable source was warm.
Median thread CPU ns over twelve alternating pairs follow.

| Bytes | Before | After |
| ---: | ---: | ---: |
| 0 | 20.85 | 6.37 |
| 1 | 36.47 | 16.59 |
| 16 | 91.47 | 16.92 |
| 1,025 | 2,480.78 | 44.22 |
| 65,536 | 136,344.60 | 950.65 |
| 3,145,728 | 6,439,908.84 | 65,411.44 |

A separate run summed each returned byte before release. The 3 MiB
case moved from 6.65 to 0.238 ms per call. These probes exclude file
and process I/O.
