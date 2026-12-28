# Small heap array-builder appends

[Arm's size classes for copying](https://github.com/ARM-software/optimized-routines/blob/6af9c3ffa027a5095cea10cc920a969bffd93ba2/string/aarch64/memcpy.S#L40-L71)
suggest checking whether constant byte counts beat a dynamic call for
tiny transfers. [Plan 363](363-full-slice-append.md) exposed a
single-sample cost while speeding up long runs. Compare skipping the
reserve call on sufficient capacity, fixed sizes, and the combination.

## Closure matrix

| Case | Invariant | Owner |
| --- | --- | --- |
| Positive stride heap, including stack header | Initial and grown capacity in bytes fits isize. After count and product checks, a positive count fitting cap minus len proves the new signed count and byte end fit too. Skip reserve only then. Otherwise preserve the same reserve and failure path. | Heap append differential against pushes, `m12_array_builder`, `array_builder_read_failures` with heap and stack positive-stride append overflow |
| Copy | Use only exact byte sizes with the same disjoint, readable source and writable destination, byte alignment and one length publication. Retain dynamic copying for all other sizes. A positive count cannot fit a zero-capacity builder. | Empty builders with zero or exact capacity, byte offsets, prefix, growth and multiple sizes in runtime tests and native probes |
| Other modes | Keep nulls, invalid counts, zero-sized elements, multiplication checks, arena chunks, alignment, Drop, build and heap ownership unchanged. No representation, ABI, IR, public or cache changes. | `region_array_builder`, `m12_array_builder`, native observer |
| Performance | Alternate matched release runtime links of the same generated PCM loop for zero, one, short and long runs. Measure growth separately, compare allocation requests, code size and scalar push baseline. | Local Plan 363 replay |

## Decision

Keep only the capacity check. A separate growth helper and selected
constant-size copies lowered singleton latency further but the split
added about 4–6% to several short runs with growth. The fixed-size
dispatch alone also slowed the three- and eight-sample runs.

On macOS arm64, 32 alternating release pairs ran the same generated
f32 loop with a three-element prefix. With space reserved, the per-arm
medians for one sample went from 9.03 to 6.87 ns. This still exceeds
the earlier scalar result in Plan 363. The median paired time change
for 1, 2, 3, 4, 8 and 16 samples ranged from −25% to −11%. With growth
those sizes cost up to 1.2% extra. Zero samples changed by 0.01 ns.
For 1,920 and 576,000 samples the measured differences depended on
execution order. No throughput conclusion for these large copies.

The ordinary and allocation-observed links checked 252 cases each per
arm, including stack headers, regions, offset inputs and growth.
The same allocation traces were observed. Linked text grew by 24 bytes.
